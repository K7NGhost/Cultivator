"""Case-local CLIP image vectors, isolated by backbone and pinned weights.

The classification worker imports this store to reuse image features. Standalone
mode lazily loads the same model for text-to-image queries and bounded backfills.
"""
import hashlib
import json
import math
from pathlib import Path
import sys
from datetime import timedelta

MODELS = {
    "openclip-vit-b-32": ("ViT-B-32", 512, "ac4f8c4b88af6d963118cbf40ad93176d092abbedfcb752601ae1866352656e6"),
    "openclip-vit-l-14": ("ViT-L-14-quickgelu", 768, "9ce2e8a8ebfff3793d7d375ad6d3c35cb9aebf3de7ace0fc7308accab7cd207e"),
}


def text(value):
    return str(value).encode("utf-8", "backslashreplace").decode("utf-8")


def quoted(value):
    return "'" + text(value).replace("'", "''") + "'"


def identity(record):
    return hashlib.sha256("\0".join(text(record[key]) for key in ("datasourceId", "jobId", "path")).encode()).hexdigest()


def fingerprint(record):
    return hashlib.sha256(json.dumps([record.get(key) for key in ("path", "mediaPath", "size", "modifiedMs")], ensure_ascii=True).encode()).hexdigest()


class ImageVectorStore:
    def __init__(self, root, model):
        import lancedb
        import pyarrow as pa
        if model not in MODELS:
            raise ValueError("Unsupported CLIP backbone")
        Path(root).mkdir(parents=True, exist_ok=True)
        self.model = model
        self.dimensions, self.revision = MODELS[model][1:]
        # Classification and chat run in separate processes. Always observe
        # completed writes instead of retaining a stale table snapshot.
        self.db = lancedb.connect(str(Path(root) / "lance"), read_consistency_interval=timedelta(0))
        self.table = self.db.create_table(model.replace("-", "_") + "_images_v1", schema=pa.schema([
            ("id", pa.string()), ("datasource_id", pa.string()), ("job_id", pa.string()),
            ("path", pa.string()), ("media_path", pa.string()), ("name", pa.string()),
            ("size", pa.uint64()), ("modified_ms", pa.string()),
            ("fingerprint", pa.string()), ("model", pa.string()), ("revision", pa.string()),
            ("vector", pa.list_(pa.float32(), self.dimensions)),
        ]), exist_ok=True)
        self.writes = 0

    def missing(self, records):
        if not records:
            return []
        saved = self.table.search().where("revision = " + quoted(self.revision) + " AND id IN (" + ",".join(quoted(identity(r)) for r in records) + ")").select(["id", "fingerprint"]).limit(len(records)).to_list()
        saved = {row["id"]: row["fingerprint"] for row in saved}
        return [record for record in records if saved.get(identity(record)) != fingerprint(record)]

    def add(self, records, vectors):
        if len(records) != len(vectors) or len(records) > 128:
            raise ValueError("Invalid bounded image-vector batch")
        rows = []
        for record, vector in zip(records, vectors):
            if len(vector) != self.dimensions or not all(math.isfinite(v) for v in vector):
                raise ValueError("Invalid CLIP image vector dimensions or values")
            norm = math.sqrt(sum(v * v for v in vector))
            if not 0.98 <= norm <= 1.02:
                raise ValueError("CLIP image vectors must be normalized")
            rows.append(dict(id=identity(record), datasource_id=text(record["datasourceId"]), job_id=text(record["jobId"]),
                             path=text(record["path"]), media_path=text(record["mediaPath"]), name=text(record["name"]),
                             size=int(record.get("size", 0)), modified_ms=json.dumps(record.get("modifiedMs")),
                             fingerprint=fingerprint(record), model=self.model, revision=self.revision, vector=vector))
        if rows:
            # Delete-before-add makes interrupted appends safe to replay. Job IDs
            # keep pending classification results separate from published media.
            self.table.delete("id IN (" + ",".join(quoted(row["id"]) for row in rows) + ")")
            self.table.add(rows)
            self.writes += 1
            if self.writes >= 128:
                self.compact()
        return len(rows)

    def prune(self, datasource, keep_jobs):
        if not keep_jobs:
            return
        self.table.delete("datasource_id = " + quoted(datasource) + " AND job_id NOT IN (" + ",".join(quoted(job) for job in keep_jobs) + ")")

    def compact(self):
        if self.table.stats()["fragment_stats"]["num_fragments"] >= 128:
            self.table.optimize(compaction_options={"target_rows_per_fragment": 65536})
        self.writes = 0

    def finish(self):
        from lancedb.index import BTree, Bitmap, IvfPq
        self.compact()
        total = self.table.count_rows()
        indices = self.table.list_indices()
        if total >= 4096 and not any("id" in index.columns for index in indices):
            self.table.create_index("id", config=BTree())
        if total >= 4096 and not any("job_id" in index.columns for index in indices):
            self.table.create_index("job_id", config=Bitmap())
        if total >= 4096 and not any("vector" in index.columns for index in indices):
            self.table.create_index("vector", config=IvfPq(distance_type="cosine", num_partitions=max(1, min(256, total // 256)), num_sub_vectors=64))
        return total

    def search(self, vector, jobs, limit):
        if not jobs:
            return []
        if len(vector) != self.dimensions or not 1 <= limit <= 100:
            raise ValueError("Invalid image query")
        where = "job_id IN (" + ",".join(quoted(job) for job in jobs) + ") AND revision = " + quoted(self.revision)
        return self.table.search(vector).metric("cosine").where(where, prefilter=True).refine_factor(5).limit(limit).to_list()


class ClipEncoder:
    def __init__(self, model_root, model):
        import torch
        import open_clip
        import pillow_heif
        self.torch = torch
        torch.set_num_threads(4)
        self.device = "cuda" if torch.cuda.is_available() else "cpu"
        import os
        if os.environ.get("CULTIVATOR_REQUIRE_CUDA") == "1" and self.device != "cuda":
            raise RuntimeError("NVIDIA GPU detected but CLIP CUDA is unavailable. Repair the media CUDA runtime.")
        self.device_name = torch.cuda.get_device_name(0) if self.device == "cuda" else "CPU"
        self.model_id = model
        self.architecture = MODELS[model][0]
        self.root = model_root
        self.model = None
        self.preprocess = None
        self.tokenizer = open_clip.get_tokenizer(self.architecture)
        pillow_heif.register_heif_opener(depth_images=False, aux_images=False, decode_threads=1)

    def load(self, images):
        import open_clip
        if self.model is not None and (not images or self.model.visual is not None):
            return
        self.model, _, self.preprocess = open_clip.create_model_and_transforms(self.architecture,
            pretrained=str(Path(self.root) / self.model_id / "open_clip_model.safetensors"), device="cpu")
        if not images:
            # Text queries need only the text tower, leaving VRAM for BGE/Qwen.
            self.model.visual = None
        self.model = self.model.to(self.device).eval()

    def precision(self):
        from contextlib import nullcontext
        return self.torch.autocast("cuda", dtype=self.torch.float16) if self.device == "cuda" else nullcontext()

    def query(self, query):
        self.load(False)
        with self.torch.inference_mode(), self.precision():
            return self.model.encode_text(self.tokenizer([text(query)]).to(self.device), normalize=True).float().cpu()[0].tolist()

    def images(self, records):
        from PIL import Image, ImageOps
        if len(records) > 8:
            raise ValueError("Image backfills are limited to eight images per batch")
        if not records:
            return [], [], []
        self.load(True)
        # Bound decode memory; backfill requests contain at most eight images.
        tensors, valid, errors = [], [], []
        for record in records:
            try:
                with Image.open(record.get("readPath", record["mediaPath"])) as source:
                    source.draft("RGB", (1024, 1024))
                    image = ImageOps.exif_transpose(source).convert("RGB")
                    image.thumbnail((1024, 1024))
                    tensors.append(self.preprocess(image))
                    valid.append(record)
            except Exception as error:
                errors.append({"path": record["path"], "error": str(error)})
        def encode(part):
            try:
                with self.torch.inference_mode(), self.precision():
                    return self.model.encode_image(self.torch.stack(part).to(self.device), normalize=True).float().cpu().tolist()
            except self.torch.cuda.OutOfMemoryError:
                if len(part) == 1:
                    raise
            self.torch.cuda.empty_cache()
            middle = len(part) // 2
            return encode(part[:middle]) + encode(part[middle:])
        return valid, encode(tensors) if tensors else [], errors


def main():
    root, models = sys.argv[1:3]
    stores, encoders = {}, {}
    print(json.dumps({"ready": True}), flush=True)
    for line in sys.stdin:
        try:
            request = json.loads(line)
            model = request["model"]
            if model not in stores:
                stores[model] = ImageVectorStore(root, model)
            store = stores[model]
            op = request["op"]
            if op == "missing":
                response = {"records": store.missing(request["records"])}
            elif op == "finish":
                response = {"total": store.finish()}
                encoders.clear()
                torch = sys.modules.get("torch")
                if torch is not None and torch.cuda.is_available():
                    torch.cuda.empty_cache()
            else:
                if model not in encoders:
                    # Queries retain only the small text tower of each backbone.
                    encoders[model] = ClipEncoder(models, model)
                encoder = encoders[model]
                if op == "index":
                    valid, vectors, errors = encoder.images(request["records"])
                    response = {"stored": store.add(valid, vectors), "failed": len(errors), "errors": errors}
                elif op == "search":
                    rows = store.search(encoder.query(request["query"]), request["jobs"], request["limit"])
                    response = {"hits": [dict(group="image:" + row["id"], stage="3", kind="image", source=row["path"],
                        body="CLIP image candidate: " + row["name"], chunk=0, datasourceId=row["datasource_id"], jobId=row["job_id"],
                        imagePath=row["path"], modelId=row["model"], modelRevision=row["revision"], distance=row["_distance"]) for row in rows]}
                    for hit, row in zip(response["hits"], rows):
                        hit.update(imageSize=row["size"], imageModified=json.loads(row["modified_ms"]), imageMediaPath=row["media_path"])
                else:
                    raise ValueError("Unknown image-vector operation")
                response.update(device=encoder.device, deviceName=encoder.device_name)
            print(json.dumps(response), flush=True)
        except Exception as error:
            print(json.dumps({"error": str(error)}), flush=True)


if __name__ == "__main__":
    main()

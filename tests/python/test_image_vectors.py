import importlib.util
import os
from pathlib import Path
import tempfile
import unittest

spec = importlib.util.spec_from_file_location("image_vectors", Path(__file__).resolve().parents[2] / "src-tauri/src/scripting/worker/image_vectors.py")
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


def record(**changes):
    return dict(datasourceId="source'1", jobId="job'1", path="/evidence/image.jpg", mediaPath="/stage/image.jpg", name="image.jpg", size=100, modifiedMs=123, **changes)


def vector(dimensions=512, axis=0):
    values = [0.0] * dimensions
    values[axis] = 1.0
    return values


@unittest.skipUnless(importlib.util.find_spec("lancedb"), "requires LanceDB integration dependencies")
class ImageVectors(unittest.TestCase):
    def test_persistence_reuse_version_replacement_and_model_isolation(self):
        with tempfile.TemporaryDirectory() as root:
            image = record()
            store = module.ImageVectorStore(root, "openclip-vit-b-32")
            self.assertEqual(store.missing([image]), [image])
            self.assertEqual(store.add([image], [vector()]), 1)
            store.finish()
            store = module.ImageVectorStore(root, "openclip-vit-b-32")
            self.assertEqual(store.missing([image]), [])
            large = module.ImageVectorStore(root, "openclip-vit-l-14")
            self.assertEqual(large.missing([image]), [image])
            large.add([image], [vector(768)])
            image = {**image, "modifiedMs": 124}
            self.assertEqual(store.missing([image]), [image])
            store.add([image], [vector(axis=1)])
            store.add([image], [vector(axis=1)])  # interrupted batch replay
            self.assertEqual(store.table.count_rows(), 1)
            rows = store.search(vector(axis=1), ["job'1"], 8)
            self.assertEqual(len(rows), 1)
            self.assertEqual(rows[0]["modified_ms"], "124")
            self.assertAlmostEqual(rows[0]["_distance"], 0, places=5)
            self.assertEqual(large.table.count_rows(), 1)

    def test_completed_job_filter_and_prune_preserve_other_sources_and_pending_jobs(self):
        with tempfile.TemporaryDirectory() as root:
            store = module.ImageVectorStore(root, "openclip-vit-b-32")
            images = [record(), {**record(), "jobId": "pending"}, {**record(), "datasourceId": "other", "jobId": "other"}]
            store.add(images, [vector(), vector(axis=1), vector(axis=2)])
            from lancedb.index import Bitmap
            store.table.create_index("job_id", config=Bitmap())
            hits = store.search(vector(axis=1), ["job'1"], 8)
            self.assertEqual([r["job_id"] for r in hits], ["job'1"])
            store.prune("source'1", ["pending"])
            self.assertEqual(store.table.count_rows(), 2)
            self.assertEqual(store.search(vector(), ["job'1"], 8), [])
            self.assertEqual(len(store.search(vector(), ["pending", "other"], 8)), 2)

    def test_open_reader_observes_new_classification_vectors_from_another_connection(self):
        with tempfile.TemporaryDirectory() as root:
            writer = module.ImageVectorStore(root, "openclip-vit-b-32")
            reader = module.ImageVectorStore(root, "openclip-vit-b-32")
            self.assertEqual(reader.search(vector(), ["job'1"], 8), [])
            writer.add([record()], [vector()])
            self.assertEqual(reader.missing([record()]), [])
            self.assertEqual(len(reader.search(vector(), ["job'1"], 8)), 1)
            writer.add([{**record(), "modifiedMs": 999}], [vector(axis=1)])
            self.assertEqual(reader.search(vector(axis=1), ["job'1"], 8)[0]["modified_ms"], "999")

    def test_invalid_vectors_fail_before_replacing_a_valid_record(self):
        with tempfile.TemporaryDirectory() as root:
            store = module.ImageVectorStore(root, "openclip-vit-b-32")
            store.add([record()], [vector()])
            for invalid in ([0.0] * 512, vector(768), [float("nan")] + [0.0] * 511):
                with self.assertRaises(ValueError):
                    store.add([record()], [invalid])
            self.assertEqual(store.table.count_rows(), 1)
            self.assertEqual(store.search(vector(), [], 8), [])

    def test_malformed_evidence_paths_are_safe_at_the_arrow_boundary(self):
        with tempfile.TemporaryDirectory() as root:
            store = module.ImageVectorStore(root, "openclip-vit-b-32")
            image = {**record(), "path": "/image\udc9d.jpg"}
            store.add([image], [vector()])
            self.assertEqual(store.missing([image]), [])
            self.assertEqual(store.search(vector(), ["job'1"], 1)[0]["path"], r"/image\udc9d.jpg")

    @unittest.skipUnless(os.environ.get("CULTIVATOR_IMAGE_ANN_TEST"), "optional 4096-vector ANN integration test")
    def test_ann_and_scalar_indexes_filter_jobs_and_include_new_unindexed_images(self):
        import numpy as np
        with tempfile.TemporaryDirectory() as root:
            store = module.ImageVectorStore(root, "openclip-vit-b-32")
            values = np.random.default_rng(42).normal(size=(4096, 512)).astype("float32")
            values /= np.linalg.norm(values, axis=1, keepdims=True)
            for start in range(0, len(values), 128):
                records = [{**record(), "path": f"/image/{i}.jpg", "jobId": "published" if i < 2048 else "pending"} for i in range(start, start + 128)]
                store.add(records, values[start:start + 128].tolist())
            self.assertEqual(store.finish(), 4096)
            self.assertEqual(store.finish(), 4096)  # reuse existing indexes
            self.assertEqual(len(store.table.list_indices()), 3)
            matches = store.search(values[0].tolist(), ["published"], 8)
            self.assertEqual(matches[0]["path"], "/image/0.jpg")
            self.assertTrue(all(hit["job_id"] == "published" for hit in matches))
            image = {**record(), "path": "/image/new.jpg", "jobId": "new"}
            store.add([image], [vector()])
            self.assertEqual(store.search(vector(), ["new"], 8)[0]["path"], image["path"])


if __name__ == "__main__":
    unittest.main()

import { expect, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import { ArtifactRowDetails } from "../src/features/artifacts/components/ArtifactRowDetails";
import { artifactFieldLabel, readableArtifactValue } from "../src/features/artifacts/utils/readableArtifactValue";

test("phone arrays and encoded containers are readable while zero and false are preserved", () => {
  expect(readableArtifactValue(["+1 555-0100"])).toBe("+1 555-0100");
  expect(readableArtifactValue('["one","two"]')).toBe("one\ntwo");
  expect(readableArtifactValue([])).toBe("–");
  expect(readableArtifactValue({})).toBe("–");
  expect(readableArtifactValue(false)).toBe("false");
  expect(readableArtifactValue(0)).toBe("0");
  expect(readableArtifactValue("ordinary [evidence] text")).toBe("ordinary [evidence] text");
});

test("nested provenance hover text uses labels and original paths instead of JSON escapes", () => {
  const text=readableArtifactValue([{filePath:"D:\\case.zip",provenance:{archiveMember:"phone/contacts2.db",metadata:{size:471040}}}]);
  expect(text).toContain("File Path: D:\\case.zip");
  expect(text).toContain("Archive Member: phone/contacts2.db");
  expect(text).toContain("Size: 471040");
  expect(text).not.toContain('{"');
  expect(artifactFieldLabel("ruleId")).toBe("Rule ID");
});

test("contact details show sources as cards and metadata as fields, never a raw JSON copy", () => {
  const values={name:"Test Contact",phones:["+1 555-0100"],normalization:{ruleId:"android.contacts.v1",schemaVersion:1},sources:[{filePath:"case.zip",provenance:{archiveMember:"phone/contacts2.db"}},{filePath:"other.zip"}],timestamps:[]};
  const html=renderToStaticMarkup(<ArtifactRowDetails columns={Object.keys(values).map(key=>({key,label:key}))} values={values} timeZone="UTC" occurrences={1} onClose={()=>{}} />);
  expect(html).toContain("Source 1");
  expect(html).toContain("Source 2");
  expect(html).toContain("Archive Member");
  expect(html).toContain("Rule ID");
  expect(html).toContain("android.contacts.v1");
  expect(html).not.toContain("Raw:");
  expect(html).not.toContain('{&quot;');
  expect(html).not.toContain('[&quot;');
});

test("evidence markup stays inert inside structured fields", () => {
  const html=renderToStaticMarkup(<ArtifactRowDetails columns={[{key:"values",label:"Values"}]} values={{values:[{name:'<img src=x onerror="alert(1)">'}]}} timeZone="UTC" occurrences={1} onClose={()=>{}} />);
  expect(html).toContain("&lt;img");
  expect(html).not.toContain("<img");
});

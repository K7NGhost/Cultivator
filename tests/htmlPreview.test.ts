import { expect, test } from "bun:test";
import { decodeHtmlPreview, MAX_HTML_PREVIEW_BYTES } from "../src/features/files/services/htmlPreview";

const encoded = (text: string) => new TextEncoder().encode(text).buffer;

test("HTML previews decode UTF-8 and honor BOMs over conflicting charset declarations", () => {
  expect(decodeHtmlPreview(encoded("<h1>Résumé — evidence</h1>")).content).toContain("Résumé — evidence");
  const text = '\ufeff<meta charset="windows-1252"><p>日本語</p>';
  const result = decodeHtmlPreview(encoded(text));
  expect(result.encoding).toBe("utf-8");
  expect(result.content).toContain("日本語");
  expect(result.truncated).toBe(false);
});

test("UTF-16 HTML and legacy HTML charset declarations render readable text", () => {
  const source = "<html><body>Café</body></html>";
  for (const bigEndian of [false, true]) {
    const bytes = new Uint8Array(2 + source.length * 2);
    const view = new DataView(bytes.buffer);
    view.setUint16(0, 0xfeff, !bigEndian);
    for (let index = 0; index < source.length; index++) view.setUint16(2 + index * 2, source.charCodeAt(index), !bigEndian);
    expect(decodeHtmlPreview(bytes.buffer).content).toBe(source);
  }
  const header = new TextEncoder().encode('<meta http-equiv="Content-Type" content="text/html; charset=windows-1252"><p>');
  const bytes = new Uint8Array([...header, 0x93, ...new TextEncoder().encode("Evidence"), 0x94, 0xe9]);
  const legacy = decodeHtmlPreview(bytes.buffer);
  expect(legacy.encoding).toBe("windows-1252");
  expect(legacy.content).toEndWith("“Evidence”é");
  expect(decodeHtmlPreview(encoded('<meta charset="invalid-charset"><p>Still visible</p>')).encoding).toBe("utf-8");
});

test("large HTML is bounded and reports truncation while exact-limit files are complete", () => {
  const bytes = new Uint8Array(MAX_HTML_PREVIEW_BYTES + 1).fill(65);
  const limited = decodeHtmlPreview(bytes.buffer);
  expect(limited.truncated).toBe(true);
  expect(limited.content.length).toBe(MAX_HTML_PREVIEW_BYTES);
  expect(decodeHtmlPreview(bytes.slice(0, MAX_HTML_PREVIEW_BYTES).buffer).truncated).toBe(false);
});

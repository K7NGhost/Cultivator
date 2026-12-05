// Keep in sync with preview::html::MAX_HTML_PREVIEW_BYTES.
export const MAX_HTML_PREVIEW_BYTES = 2 * 1024 * 1024;

export function decodeHtmlPreview(buffer: ArrayBuffer) {
  const bytes = new Uint8Array(buffer);
  const prefix = bytes.subarray(0, MAX_HTML_PREVIEW_BYTES);
  let encoding = "utf-8";
  if (prefix[0] === 0xff && prefix[1] === 0xfe) encoding = "utf-16le";
  else if (prefix[0] === 0xfe && prefix[1] === 0xff) encoding = "utf-16be";
  else if (!(prefix[0] === 0xef && prefix[1] === 0xbb && prefix[2] === 0xbf)) {
    const header = new TextDecoder("windows-1252").decode(prefix.subarray(0, 1024));
    const declared = header.match(/<meta\b[^>]*\bcharset\s*=\s*["']?\s*([a-z0-9._-]+)/i)?.[1];
    if (declared) {
      try { encoding = new TextDecoder(declared).encoding; } catch { /* Fall back to UTF-8. */ }
    }
  }
  const decoder = new TextDecoder(encoding);
  return { content: decoder.decode(prefix), encoding: decoder.encoding, truncated: bytes.length > prefix.length };
}

/** Parse in an inert template; evidence markup is never attached to the app DOM. */
export function buildHtmlPreviewDocument(content: string) {
  const template = document.createElement("template");
  template.innerHTML = content;
  template.content.querySelectorAll("script, noscript, template, iframe, frame, frameset, object, embed, base, meta, link").forEach(node => node.remove());
  for (const node of template.content.querySelectorAll("*")) {
    for (const attribute of Array.from(node.attributes)) {
      const name = attribute.name.toLowerCase();
      const value = attribute.value.trim();
      const isHref = name === "href" || name.endsWith(":href");
      if (name.startsWith("on") || ["srcdoc", "srcset", "action", "formaction", "target", "ping", "background"].includes(name) ||
          (isHref && !value.startsWith("#")) ||
          (name === "src" && !(node.tagName === "IMG" && /^data:image\//i.test(value)))) {
        node.removeAttributeNode(attribute);
      }
    }
  }
  const policy = "default-src 'none'; script-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:; connect-src 'none'; frame-src 'none'; base-uri 'none'; form-action 'none'";
  return `<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="${policy}"><meta name="referrer" content="no-referrer"><style>html{color-scheme:light}body{margin:16px;background:white;color:black;overflow-wrap:anywhere}img{max-width:100%;height:auto}</style></head><body>${template.innerHTML}</body></html>`;
}

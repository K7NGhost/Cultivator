import { expect, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import { ChatAnswer } from "../src/features/chat/ChatAnswer";

test("chat references only supplied evidence and renders model HTML as inert text", () => {
  const source = { id: "E1", group: "1:row:0", stage: "1", source: "/messages.db", body: "Phone paired", chunk: 0, methods: ["Tantivy", "SQLite"] };
  const html = renderToStaticMarkup(<ChatAnswer text={'Paired phone [E1]. Unknown [E9]. <img src=x onerror=alert(1)>'} sources={[source]} select={() => {}} />);
  expect(html).toContain("<button");
  expect(html).toContain("/messages.db");
  expect(html).toContain("[E9]");
  expect(html).toContain("&lt;img");
  expect(html).not.toContain("<img");
});

test("grouped citations render each supplied reference and preserve unknown groups as text", () => {
  const sources = ["E1", "E2"].map(id => ({ id, group: id, stage: "1", source: "/messages.db", body: "Record", chunk: 0, methods: ["SQLite"] }));
  const html = renderToStaticMarkup(<ChatAnswer text="Message records [E1, E2]. Unknown [E1, E9]." sources={sources} select={() => {}} />);
  expect(html.match(/<button/g)).toHaveLength(2);
  expect(html).toContain("[E1, E9]");
});

test("Markdown formatting preserves citations in headings, emphasis, lists and tables while leaving code literal", () => {
  const sources = ["E1", "E2"].map(id => ({ id, group: id, stage: "1", source: "/messages.db", body: "Record", chunk: 0, methods: ["SQLite"] }));
  const text = ["## Evidence", "", "**Connected handset [E1].**", "", "- *Message record* [E2]", "", "| Finding | Evidence |", "| --- | --- |", "| Pairing | [E1, E2] |", "", "`[E1]`", "", "```text", "Literal [E2]", "```"].join("\n");
  const html = renderToStaticMarkup(<ChatAnswer text={text} sources={sources} select={() => {}} />);
  expect(html).toContain("<h2>Evidence</h2>");
  expect(html).toContain("<strong>");
  expect(html).toContain("<em>Message record</em>");
  expect(html).toContain("<ul>");
  expect(html).toContain("<table>");
  expect(html.match(/<button/g)).toHaveLength(4);
  expect(html).toContain("<code>[E1]</code>");
  expect(html).toContain('<code class="language-text">Literal [E2]');
});

test("Markdown cannot load images, execute HTML or turn unsafe links into clickable URLs", () => {
  const text = '![Remote image](https://example.invalid/tracker.png) ![Local image](file:///private/photo.jpg) ![Data image](data:image/png;base64,abcd)\n\n[Unsafe](javascript:alert%281%29)\n\n<script>alert(1)</script>\n\n[Documentation](https://example.invalid/docs)';
  const html = renderToStaticMarkup(<ChatAnswer text={text} sources={[]} select={() => {}} />);
  expect(html).toContain("Remote image");
  expect(html).toContain("Local image");
  expect(html).not.toContain("<img");
  expect(html).not.toContain("tracker.png");
  expect(html).not.toContain("file:///");
  expect(html).not.toContain("data:image");
  expect(html).not.toContain("javascript:");
  expect(html).not.toContain("<script");
  expect(html).toContain('href="https://example.invalid/docs"');
  expect(html).toContain('rel="noopener noreferrer"');
});

test("citation-like text inside links stays a link label and incomplete streamed citations stay text", () => {
  const source = { id: "E1", group: "row", stage: "1", source: "/messages.db", body: "Record", chunk: 0, methods: ["SQLite"] };
  const partial = renderToStaticMarkup(<ChatAnswer text="**Finding [E1" sources={[source]} select={() => {}} />);
  expect(partial).not.toContain("<button");
  const html = renderToStaticMarkup(<ChatAnswer text="[[E1]](https://example.invalid/) and [E1]." sources={[source]} select={() => {}} />);
  expect(html.match(/<button/g)).toHaveLength(1);
  expect(html).toContain('rel="noopener noreferrer">[E1]</a>');
});

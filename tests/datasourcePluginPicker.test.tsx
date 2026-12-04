import { expect, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import { DatasourcePluginPicker } from "../src/features/plugins/components/DatasourcePluginPicker";
import { getPluginOptionValues } from "../src/features/plugins/utils/pluginSelection";
import type { PythonPlugin } from "../src/features/plugins/model/types";

const plugin: PythonPlugin = {
  id: "android-artifacts", name: "Android Artifacts", author: "Test", version: "1",
  description: "Parse Android evidence", type: "Artifacts", target: "android",
  mode: "each_file", entry: "plugin.py", function: "run",
  options: [
    { id: "depth", label: "Parsing depth", description: "Choose the scan depth", type: "select", defaultValue: "fast",
      choices: [{ value: "fast", label: "Fast" }, { value: "full", label: "Full" }] },
    { id: "deleted", label: "Include deleted records", type: "checkbox", defaultValue: "true", choices: [] },
  ],
};

function renderPicker(overrides: Partial<Parameters<typeof DatasourcePluginPicker>[0]> = {}) {
  return renderToStaticMarkup(<DatasourcePluginPicker
    plugins={[plugin]} selectedPluginIds={[plugin.id]} setSelectedPluginIds={() => {}}
    pluginOptionValues={{ [plugin.id]: { depth: "full", deleted: "false" } }} setPluginOptionValues={() => {}}
    datasourceName="Phone" sourceCount={2} isPluginsLoading={false} error={null} {...overrides}
  />);
}

test("datasource picker renders configurable options and keeps edited select/checkbox values", () => {
  const html = renderPicker();
  expect(html).toContain("Parsing depth");
  expect(html).toContain('<option value="full" selected="">Full</option>');
  expect(html).toMatch(/aria-label="Include deleted records"[^>]*aria-checked="false"|aria-checked="false"[^>]*aria-label="Include deleted records"/);
  expect(html).toContain("Phone");
  expect(html).not.toContain("does not expose configurable options");
});

test("a pending catalog disables selection and catalog failures are visible", () => {
  const loading = renderPicker({ plugins: [], isPluginsLoading: true });
  expect(loading).toMatch(/<fieldset[^>]*disabled=""/);
  expect(loading).toContain("Loading plugins");
  const failed = renderPicker({ plugins: [], selectedPluginIds: [], error: "Catalog unavailable" });
  expect(failed).toContain('role="alert"');
  expect(failed).toContain("Catalog unavailable");
});

test("plugin run options fill missing defaults while preserving explicit false values and overrides", () => {
  const overrides = { [plugin.id]: { deleted: "false" } };
  const options = getPluginOptionValues([plugin], overrides);
  expect(options[plugin.id]).toEqual({ depth: "fast", deleted: "false" });
  expect(overrides[plugin.id]).toEqual({ deleted: "false" });
  expect(getPluginOptionValues([plugin])[plugin.id]).toEqual({ depth: "fast", deleted: "true" });
});

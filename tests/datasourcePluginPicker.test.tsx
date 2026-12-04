import { expect, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import { DatasourcePluginPicker } from "../src/features/plugins/components/DatasourcePluginPicker";
import { getPluginOptionValues } from "../src/features/plugins/utils/pluginSelection";
import type { PythonPlugin } from "../src/features/plugins/model/types";
import { getCategoryPlugins, getRecommendedPluginIds } from "../src/features/plugins/utils/pluginRecommendations";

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

test("datasource picker starts with recommendation cards and preserves access to the full catalog", () => {
  const html = renderPicker();
  for (const label of ["iOS", "Android", "Map", "Drone", "Other"]) expect(html).toContain(`Browse ${label} plugins`);
  expect(html).toContain("Android Artifacts + Image Metadata");
  expect(html).toContain("All plugins");
  expect(html).toContain("Review selected (1)");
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

test("Image Metadata starts with every checkbox off and still accepts explicit opt-ins", async () => {
  const text = await Bun.file(new URL("../src-tauri/src/plugins/builtin/image_metadata.toml", import.meta.url)).text();
  const manifest = Bun.TOML.parse(text) as unknown as PythonPlugin;
  const checkboxes = manifest.options!.filter((option) => option.type === "checkbox");
  expect(checkboxes.length).toBeGreaterThan(0);
  const defaults = getPluginOptionValues([manifest])[manifest.id];
  for (const option of checkboxes) {
    expect(option.defaultValue).toBe("false");
    expect(defaults[option.id]).toBe("false");
  }
  expect(getPluginOptionValues([manifest], { [manifest.id]: { hashMedia: "true" } })[manifest.id].hashMedia).toBe("true");
});

const catalog: PythonPlugin[] = [
  plugin,
  { ...plugin, id: "ios-artifacts", target: "ios" },
  { ...plugin, id: "ios-custom", target: "ios" },
  ...["image-metadata", "map-files", "drone-telemetry", "archive-extractor"].map((id) => ({ ...plugin, id, target: "other" as const })),
  { ...plugin, id: "windows-tool", target: "windows" },
  { ...plugin, id: "vehicle-artifacts", target: "infotainment" },
];

test("mobile recommendations select the platform artifacts parser and shared Image Metadata once", () => {
  expect(getRecommendedPluginIds(catalog, "ios")).toEqual(["ios-artifacts", "image-metadata"]);
  expect(getRecommendedPluginIds(catalog, "android")).toEqual(["android-artifacts", "image-metadata"]);
  expect(getCategoryPlugins(catalog, "ios").map((p) => p.id)).toEqual(["ios-artifacts", "ios-custom", "image-metadata"]);
  expect(getCategoryPlugins(catalog, "android").map((p) => p.id)).toEqual(["android-artifacts", "image-metadata"]);
  expect(getRecommendedPluginIds([plugin], "android")).toEqual(["android-artifacts"]);
});

test("Map and Drone expose only their dedicated plugins while Other retains supporting tools", () => {
  expect(getCategoryPlugins(catalog, "map").map((p) => p.id)).toEqual(["map-files"]);
  expect(getRecommendedPluginIds(catalog, "map")).toEqual(["map-files"]);
  expect(getCategoryPlugins(catalog, "drone").map((p) => p.id)).toEqual(["drone-telemetry"]);
  expect(getRecommendedPluginIds(catalog, "drone")).toEqual(["drone-telemetry"]);
  expect(getCategoryPlugins(catalog, "other").map((p) => p.id)).toEqual(["image-metadata", "archive-extractor", "windows-tool", "vehicle-artifacts"]);
  expect(getRecommendedPluginIds(catalog, "other")).toEqual(["archive-extractor"]);
});

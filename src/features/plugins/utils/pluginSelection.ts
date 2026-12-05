import type { PythonPlugin } from "../model/types";

export type PluginOptionValues = Record<string, Record<string, string>>;

export function getPluginOptionValues(plugins: PythonPlugin[], overrides: PluginOptionValues = {}): PluginOptionValues {
  return Object.fromEntries(plugins.map((plugin) => [plugin.id, {
    ...Object.fromEntries((plugin.options ?? []).map((option) => [option.id, option.defaultValue])),
    ...overrides[plugin.id],
  }]));
}

import { useEffect, useState } from "react";
import type { PythonPlugin } from "../model/types";
import { listPythonPlugins } from "../services/pluginRepository";
import { getPluginOptionValues, type PluginOptionValues } from "../utils/pluginSelection";
const noPlugins: readonly string[] = [];

export function useDatasourcePluginSelection(enabled: boolean, initialPluginIds: readonly string[] = noPlugins) {
  const [availablePlugins, setAvailablePlugins] = useState<PythonPlugin[]>([]);
  const [selectedPluginIds, setSelectedPluginIds] = useState<string[]>([]);
  const [pluginOptionValues, setPluginOptionValues] = useState<PluginOptionValues>({});
  const [isPluginsLoading, setIsPluginsLoading] = useState(false);
  const [pluginLoadError, setPluginLoadError] = useState<string | null>(null);

  useEffect(() => {
    if (!enabled) return;
    let current = true;
    setAvailablePlugins([]);
    setSelectedPluginIds([...initialPluginIds]);
    setPluginOptionValues({});
    setIsPluginsLoading(true);
    setPluginLoadError(null);
    void listPythonPlugins().then((plugins) => {
      if (!current) return;
      setAvailablePlugins(plugins);
      const installed = new Set(plugins.map((plugin) => plugin.id));
      setSelectedPluginIds((ids) => ids.filter((id) => installed.has(id)));
      setPluginOptionValues(getPluginOptionValues(plugins));
    }).catch((error: unknown) => {
      if (!current) return;
      setPluginLoadError(error instanceof Error ? error.message : String(error));
      setSelectedPluginIds([]);
    }).finally(() => {
      if (current) setIsPluginsLoading(false);
    });
    return () => { current = false; };
  }, [enabled, initialPluginIds]);

  return { availablePlugins, selectedPluginIds, setSelectedPluginIds, pluginOptionValues,
    setPluginOptionValues, isPluginsLoading, pluginLoadError };
}

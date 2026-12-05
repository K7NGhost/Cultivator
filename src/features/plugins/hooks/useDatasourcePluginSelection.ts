import { useEffect, useState } from "react";
import type { PythonPlugin } from "../model/types";
import { listPythonPlugins } from "../services/pluginRepository";
import { getPluginOptionValues, type PluginOptionValues } from "../utils/pluginSelection";

export function useDatasourcePluginSelection(enabled: boolean, datasourceId?: string) {
  const [availablePlugins, setAvailablePlugins] = useState<PythonPlugin[]>([]);
  const [selectedPluginIds, setSelectedPluginIds] = useState<string[]>([]);
  const [pluginOptionValues, setPluginOptionValues] = useState<PluginOptionValues>({});
  const [isPluginsLoading, setIsPluginsLoading] = useState(false);
  const [pluginLoadError, setPluginLoadError] = useState<string | null>(null);

  useEffect(() => {
    setAvailablePlugins([]);
    setSelectedPluginIds([]);
    setPluginOptionValues({});
    setIsPluginsLoading(enabled);
    setPluginLoadError(null);
    if (!enabled) return;
    let current = true;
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
  }, [enabled, datasourceId]);

  return { availablePlugins, selectedPluginIds, setSelectedPluginIds, pluginOptionValues,
    setPluginOptionValues, isPluginsLoading, pluginLoadError };
}

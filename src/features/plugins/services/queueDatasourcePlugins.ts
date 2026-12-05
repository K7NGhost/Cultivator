import type { CaseRecord } from "@/features/cases";
import { notifyDataSourcesChanged } from "@/features/datasources/services/dataSourceRepository";
import type { DataSourceRecord } from "@/features/datasources/model/types";
import type { PythonPlugin, SubmittedPluginRun } from "../model/types";
import { getPluginOptionValues, type PluginOptionValues } from "../utils/pluginSelection";
import { cancelDatasourcePluginRun, pluginRunUpdatedDatasourcePaths, submitDatasourcePlugins, waitForPluginRun } from "./pluginRepository";
import { createPluginRunId, showPluginRunFailedToast, showPluginRunFinishedToasts, showPluginRunStartedToast } from "../utils/pluginToasts";

/** Both datasource entry points submit the same options and monitor the persisted run. */
export async function queueDatasourcePlugins(input: {
  activeCase: CaseRecord;
  datasource: DataSourceRecord;
  plugins: PythonPlugin[];
  pluginIds: string[];
  pluginOptions: PluginOptionValues;
}) {
  if (!input.pluginIds.length) throw new Error("Select at least one plugin to run.");
  const runId = createPluginRunId();
  const pluginMap = new Map(input.plugins.map((plugin) => [plugin.id, plugin]));
  const toastId = showPluginRunStartedToast({
    datasourceName: input.datasource.name,
    jobs: input.pluginIds.map((pluginId) => ({ pluginId, pluginName: pluginMap.get(pluginId)?.name ?? pluginId })),
    onCancel: async () => { await cancelDatasourcePluginRun(runId); },
    pluginCount: input.pluginIds.length,
    runId,
  });
  const reportFailure = (error: unknown) => showPluginRunFailedToast({
    datasourceName: input.datasource.name, error, runId, toastId,
  });
  let submission: SubmittedPluginRun;
  try {
    submission = await submitDatasourcePlugins({
      caseDatabasePath: input.activeCase.databasePath,
      caseFolderPath: input.activeCase.folderPath,
      datasourceId: input.datasource.id,
      pluginIds: [...input.pluginIds],
      pluginOptions: getPluginOptionValues(input.plugins.filter((p) => input.pluginIds.includes(p.id)), input.pluginOptions),
      runId,
    });
  } catch (error) {
    reportFailure(error);
    throw error;
  }
  void waitForPluginRun(input.activeCase.databasePath, submission.runId).then((summary) => {
    showPluginRunFinishedToasts({ datasourceName: input.datasource.name, pluginMap, runId, summary, toastId });
    if (pluginRunUpdatedDatasourcePaths(summary)) notifyDataSourcesChanged(input.activeCase.id);
  }).catch(reportFailure);
  return submission;
}

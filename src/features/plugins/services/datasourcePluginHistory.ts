import { getCaseDatabase } from "@/features/cases/services/caseDatabase";

export type DatasourcePluginHistory = Record<string, {
  completedRuns: number;
  previousAttempts: number;
}>;

/** Aggregate the full datasource history, including runs older than the job list. */
export async function listDatasourcePluginHistory(caseDatabasePath: string, datasourceId: string): Promise<DatasourcePluginHistory> {
  const database = await getCaseDatabase(caseDatabasePath);
  const tables = await database.select<{ name: string }[]>(
    "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'plugin_jobs'",
  );
  if (!tables.length) return {};
  const rows = await database.select<{ plugin_id: string; completed_runs: number; previous_attempts: number }[]>(`
    SELECT plugin_id,
      SUM(CASE WHEN status = 'complete' THEN 1 ELSE 0 END) AS completed_runs,
      COUNT(*) AS previous_attempts
    FROM plugin_jobs
    WHERE datasource_id = $1 AND status IN ('complete', 'failed', 'cancelled', 'interrupted')
    GROUP BY plugin_id
  `, [datasourceId]);
  return Object.fromEntries(rows.map(row => [row.plugin_id, {
    completedRuns: row.completed_runs, previousAttempts: row.previous_attempts,
  }]));
}

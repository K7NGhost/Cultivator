import type { CustomTableView } from "./customTableGrouping";

export const ARTIFACT_FILTER_OPERATORS = [
  ["contains", "Contains"], ["notContains", "Does not contain"],
  ["equals", "Equals"], ["notEquals", "Does not equal"],
  ["startsWith", "Starts with"], ["endsWith", "Ends with"],
  ["isEmpty", "Is empty"], ["isNotEmpty", "Is not empty"],
] as const;
export type ArtifactFilterOperator = typeof ARTIFACT_FILTER_OPERATORS[number][0];
export interface ArtifactColumnFilter { key: string; operator: ArtifactFilterOperator; value: string }
export interface ArtifactRowQuery { query: string; columnFilters: ArtifactColumnFilter[] }
export const EMPTY_ARTIFACT_ROW_QUERY: ArtifactRowQuery = { query: "", columnFilters: [] };
export const filterNeedsValue = (operator: ArtifactFilterOperator) => operator !== "isEmpty" && operator !== "isNotEmpty";
export const activeColumnFilter = (filter: ArtifactColumnFilter) => !filterNeedsValue(filter.operator) || filter.value.length > 0;
export const artifactQueryActive = (filter: ArtifactRowQuery) => !!filter.query.trim() || filter.columnFilters.some(activeColumnFilter);

function cellText(value: unknown): string {
  if (value === null || value === undefined) return "";
  if (typeof value === "object") return JSON.stringify(value);
  return String(value);
}

/** Search stored values without guessing timestamp units or changing evidence. */
export function filterArtifactRows(table: CustomTableView | null, filter: ArtifactRowQuery): CustomTableView | null {
  if (!table || !artifactQueryActive(filter)) return table;
  const query = filter.query.trim().toLowerCase();
  const columns = new Set(table.columns.map(column => column.key));
  const filters = filter.columnFilters.filter(activeColumnFilter).map(item => ({ ...item, value: item.value.toLowerCase() }));
  const rows = table.rows.filter(row => {
    if (query && !table.columns.some(column => cellText(row.values[column.key]).toLowerCase().includes(query))) return false;
    return filters.every(item => {
      if (!columns.has(item.key)) return false;
      const text = cellText(row.values[item.key]).toLowerCase();
      switch (item.operator) {
        case "contains": return text.includes(item.value);
        case "notContains": return !text.includes(item.value);
        case "equals": return text === item.value;
        case "notEquals": return text !== item.value;
        case "startsWith": return text.startsWith(item.value);
        case "endsWith": return text.endsWith(item.value);
        case "isEmpty": return !text.trim();
        case "isNotEmpty": return !!text.trim();
      }
    });
  });
  return { ...table, rows, totalOccurrences: rows.reduce((total, row) => total + row.occurrenceCount, 0) };
}


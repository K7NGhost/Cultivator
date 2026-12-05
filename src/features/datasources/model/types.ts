export type DataSourceType = "logicalFiles" | "diskImage";

export type DataSourcePluginTarget =
  | "android"
  | "ios"
  | "windows"
  | "macos"
  | "infotainment"
  | "other";

export type DataSourcePlugin = {
  id: string;
  name: string;
  organizationFolder?: string;
  author: string;
  version: string;
  description: string;
  type: string;
  target: DataSourcePluginTarget;
  mode: "each_file" | "path_glob" | "path_regex";
  pathGlob?: string | string[];
  archivePathGlob?: string | string[];
  pathRegex?: string;
  entry: string;
  python?: string;
  dependencies?: string[];
  function: string;
  options?: PluginOptionDefinition[];
};

export type PluginOptionDefinition = {
  id: string;
  label: string;
  description?: string;
  type: "select" | "checkbox" | "text";
  defaultValue: string;
  choices: Array<{ value: string; label: string }>;
};

export type DataSourceRecord = {
  id: string;
  caseId: string;
  name: string;
  type: DataSourceType;
  path: string;
  paths: string[];
  originalPaths?: string[];
  manifestPath?: string;
  pluginIds: string[];
  createdAt: string;
};

export type CreateDataSourceInput = {
  caseDatabasePath: string;
  caseFolderPath: string;
  partition?: number;
  onImportStarted?: (datasourceId: string) => void;
  caseId: string;
  name: string;
  type: DataSourceType;
  paths: string[];
  plugins: DataSourcePlugin[];
};

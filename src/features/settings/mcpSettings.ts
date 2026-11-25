import { invoke } from "@tauri-apps/api/core";

export interface McpConfig {
  port: number;
  autoStart: boolean;
  allowSemantic: boolean;
  maxConcurrentRequests: number;
  timeoutSeconds: number;
}
export interface McpStatus {
  initialized: boolean;
  running: boolean;
  config: McpConfig;
  endpoint: string;
  token: string;
  database: string | null;
  error: string | null;
}
export const defaultMcpConfig: McpConfig = {
  port: 38473, autoStart: false, allowSemantic: true, maxConcurrentRequests: 2, timeoutSeconds: 120,
};
export const getMcpStatus = () => invoke<McpStatus>("mcp_status");
export const saveMcpSettings = (config: McpConfig) => invoke<McpStatus>("mcp_save_settings", { config });
export const startMcp = () => invoke<McpStatus>("mcp_start");
export const stopMcp = () => invoke<McpStatus>("mcp_stop");
export const rotateMcpToken = () => invoke<McpStatus>("mcp_rotate_token");
export function mcpClientConfiguration(status: Pick<McpStatus, "endpoint" | "token">): string {
  return JSON.stringify({ mcpServers: { cultivator: { url: status.endpoint, headers: { Authorization: `Bearer ${status.token}` } } } }, null, 2);
}

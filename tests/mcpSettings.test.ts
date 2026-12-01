import { expect, test } from "bun:test";
import { defaultMcpConfig, mcpClientConfiguration } from "../src/features/settings/mcpSettings";

test("MCP defaults keep startup opt-in and client configuration needs only the HTTP endpoint", () => {
  expect(defaultMcpConfig.autoStart).toBe(false);
  expect(defaultMcpConfig.maxConcurrentRequests).toBe(2);
  const config = JSON.parse(mcpClientConfiguration({ endpoint: "http://127.0.0.1:40001/mcp" }));
  expect(config.mcpServers.cultivator.url).toBe("http://127.0.0.1:40001/mcp");
  expect(config.mcpServers.cultivator.headers).toBeUndefined();
  expect(config.mcpServers.cultivator.command).toBeUndefined();
});

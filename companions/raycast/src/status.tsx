import { execFile } from "node:child_process";
import { promisify } from "node:util";

const execFileAsync = promisify(execFile);

export interface BakStatusData {
  state: "clean" | "drifted" | "uninitialized" | "degraded";
  tracked_agents: string[];
  drifted_count: number;
  scheduler: {
    installed: boolean;
    backend: string;
    stale: boolean;
  };
  security: {
    include_credentials: boolean;
  };
}

interface WireEnvelope<T> {
  schema_version: 1;
  ok: boolean;
  command: string;
  data: T | null;
  warnings: string[];
  error: { code: string; message: string } | null;
}

export async function runBakStatus(binary = "bak"): Promise<BakStatusData> {
  const { stdout } = await execFileAsync(binary, ["status", "--json"], {
    shell: false,
    timeout: 15_000,
    maxBuffer: 1024 * 1024,
    windowsHide: true,
  });
  const parsed = JSON.parse(stdout) as WireEnvelope<BakStatusData>;
  if (parsed.schema_version !== 1 || !parsed.ok || parsed.command !== "status" || !parsed.data) {
    throw new Error(parsed.error?.message ?? "unexpected bak status wire/v1 envelope");
  }
  return parsed.data;
}

import { execFile } from "node:child_process";
import { promisify } from "node:util";

const execFileAsync = promisify(execFile);

export interface BakSnapData {
  created: boolean;
  reason: string;
  snapshot_id: string | null;
}

interface WireEnvelope<T> {
  schema_version: 1;
  ok: boolean;
  command: string;
  data: T | null;
  warnings: string[];
  error: { code: string; message: string } | null;
}

export async function runBakSnap(binary = "bak"): Promise<BakSnapData> {
  const { stdout } = await execFileAsync(
    binary,
    ["snap", "--if-changed", "--reason=manual", "--json"],
    {
      shell: false,
      timeout: 30_000,
      maxBuffer: 1024 * 1024,
      windowsHide: true,
    },
  );
  const parsed = JSON.parse(stdout) as WireEnvelope<BakSnapData>;
  if (parsed.schema_version !== 1 || !parsed.ok || parsed.command !== "snap" || !parsed.data) {
    throw new Error(parsed.error?.message ?? "unexpected bak snap wire/v1 envelope");
  }
  return parsed.data;
}

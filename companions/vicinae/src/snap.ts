import { execFile } from "node:child_process";
import { promisify } from "node:util";

const execFileAsync = promisify(execFile);

export async function triggerBakSnap(binary = "bak"): Promise<unknown> {
  const { stdout } = await execFileAsync(
    binary,
    ["snap", "--if-changed", "--reason=manual", "--json"],
    {
      shell: false,
      timeout: 30_000,
      maxBuffer: 1024 * 1024,
    },
  );
  const parsed = JSON.parse(stdout) as {
    schema_version?: number;
    ok?: boolean;
    command?: string;
    data?: unknown;
    error?: { message?: string } | null;
  };
  if (parsed.schema_version !== 1 || !parsed.ok || parsed.command !== "snap" || !parsed.data) {
    throw new Error(parsed.error?.message ?? "unexpected bak snap wire/v1 envelope");
  }
  return parsed.data;
}

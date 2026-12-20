import { processIdentity } from "local/diagnostics";

export async function readHost(): Promise<string> {
  return await processIdentity();
}

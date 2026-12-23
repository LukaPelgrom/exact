import { pushNotes } from "local/supabase";

export async function sendBatch(login: string): Promise<boolean> {
  return await pushNotes({ login, bodies: ["First note", "Second note"] });
}

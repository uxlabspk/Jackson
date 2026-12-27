import { invoke } from "@tauri-apps/api/core";
import { open, save } from "@tauri-apps/plugin-dialog";

/** Ask where to save, then write text through the Rust backend. Returns the path or null if cancelled. */
export async function saveTextFile(defaultName: string, content: string): Promise<string | null> {
  const ext = defaultName.split(".").pop() ?? "txt";
  const path = await save({ defaultPath: defaultName, filters: [{ name: ext.toUpperCase(), extensions: [ext] }] });
  if (!path) return null;
  await invoke("write_text_file", { path, content });
  return path;
}

/** Let the user pick a file, then read it (size-capped in Rust). */
export async function openTextFile(extensions: string[]): Promise<string | null> {
  const path = await open({ multiple: false, directory: false, filters: [{ name: "File", extensions }] });
  if (!path || Array.isArray(path)) return null;
  return invoke<string>("read_text_file", { path });
}

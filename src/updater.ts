// Auto-update lewat GitHub Releases (tauri-plugin-updater).
import { relaunch } from "@tauri-apps/plugin-process";
import { check, type Update } from "@tauri-apps/plugin-updater";

export type UpdateState =
  | { kind: "idle" }
  | { kind: "checking" }
  | { kind: "none" }
  | { kind: "available"; version: string; notes?: string }
  | { kind: "downloading"; percent: number | null }
  | { kind: "error"; message: string };

let pending: Update | null = null;

export async function checkForUpdate(): Promise<UpdateState> {
  try {
    pending = await check();
    if (!pending) return { kind: "none" };
    return { kind: "available", version: pending.version, notes: pending.body ?? undefined };
  } catch (e) {
    return { kind: "error", message: String(e) };
  }
}

/** Unduh, pasang, lalu jalankan ulang aplikasi. */
export async function installUpdate(onProgress: (s: UpdateState) => void): Promise<void> {
  if (!pending) return;
  let total = 0;
  let done = 0;
  try {
    await pending.downloadAndInstall((ev) => {
      if (ev.event === "Started") total = ev.data.contentLength ?? 0;
      if (ev.event === "Progress") done += ev.data.chunkLength;
      onProgress({ kind: "downloading", percent: total > 0 ? Math.round((done / total) * 100) : null });
    });
    await relaunch();
  } catch (e) {
    onProgress({ kind: "error", message: String(e) });
  }
}

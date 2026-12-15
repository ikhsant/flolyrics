// Pembungkus perintah & event backend Rust.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export interface TrackQuery {
  title: string;
  artist: string;
  album?: string | null;
  durationMs?: number | null;
}

export interface MediaPayload {
  rawTitle: string;
  rawArtist: string;
  sourceApp: string;
  query: TrackQuery;
  trackId: string;
  positionMs: number;
  playing: boolean;
  capturedAtMs: number;
}

export type LyricSource = "custom" | "cache" | "online";

export interface LyricsResult {
  source: LyricSource;
  text: string;
  path: string;
  hasOnlineVersion: boolean;
}

export type LookupOutcome =
  | ({ status: "found" } & LyricsResult)
  | { status: "notFound"; retryAfterSecs: number };

export interface TrackSettings {
  offsetMs: number;
  romaji?: boolean | null;
}

export interface SearchCandidate {
  id: number;
  trackName: string;
  artistName: string;
  albumName: string;
  durationSecs: number | null;
  synced: boolean;
  instrumental: boolean;
  text: string;
  /** Durasi dekat dengan lagu yang diputar (≤ 10 detik). */
  durationMatch: boolean;
}

export type RomajiMode = "off" | "below" | "only";

export const api = {
  getRomajiMode: () => invoke<RomajiMode>("get_romaji_mode"),
  setRomajiMode: (mode: RomajiMode) => invoke<void>("set_romaji_mode", { mode }),
  getMediaState: () => invoke<MediaPayload | null>("get_media_state"),
  getMediaError: () => invoke<string | null>("get_media_error"),
  lookupLyrics: (query: TrackQuery, forceOnline = false) =>
    invoke<LookupOutcome>("lookup_lyrics", { query, forceOnline }),
  searchOnline: (query: TrackQuery) => invoke<string | null>("search_online", { query }),
  searchCandidates: (artist: string, title: string, durationMs?: number | null) =>
    invoke<SearchCandidate[]>("search_candidates", { artist, title, durationMs: durationMs ?? null }),
  useOnlineLyrics: (query: TrackQuery, text: string) => invoke<LyricsResult>("use_online_lyrics", { query, text }),
  openSearch: () => invoke<void>("open_search"),
  saveCustomLyrics: (query: TrackQuery, text: string) => invoke<string>("save_custom_lyrics", { query, text }),
  deleteCustomLyrics: (query: TrackQuery) => invoke<boolean>("delete_custom_lyrics", { query }),
  getTrackSettings: (query: TrackQuery) => invoke<TrackSettings>("get_track_settings", { query }),
  saveTrackSettings: (query: TrackQuery, settings: TrackSettings) =>
    invoke<void>("save_track_settings", { query, settings }),
  setLocked: (locked: boolean) => invoke<void>("set_locked", { locked }),
  getLocked: () => invoke<boolean>("get_locked"),
  openEditor: () => invoke<void>("open_editor"),
  openLyricsFolder: () => invoke<void>("open_lyrics_folder"),
};

export const events = {
  onMedia: (cb: (p: MediaPayload | null) => void): Promise<UnlistenFn> =>
    listen<MediaPayload | null>("media-update", (e) => cb(e.payload)),
  onMediaStatus: (cb: (error: string | null) => void): Promise<UnlistenFn> =>
    listen<string | null>("media-status", (e) => cb(e.payload)),
  onRomajiMode: (cb: (mode: RomajiMode) => void): Promise<UnlistenFn> =>
    listen<RomajiMode>("romaji-mode-changed", (e) => cb(e.payload)),
  onLyricsChanged: (cb: (q: TrackQuery) => void): Promise<UnlistenFn> =>
    listen<TrackQuery>("lyrics-changed", (e) => cb(e.payload)),
  onSettingsChanged: (cb: (q: TrackQuery, s: TrackSettings) => void): Promise<UnlistenFn> =>
    listen<[TrackQuery, TrackSettings]>("settings-changed", (e) => cb(e.payload[0], e.payload[1])),
  onLockChanged: (cb: (locked: boolean) => void): Promise<UnlistenFn> =>
    listen<boolean>("lock-changed", (e) => cb(e.payload)),
  onOpenSearch: (cb: () => void): Promise<UnlistenFn> => listen("open-search", () => cb()),
  onOffsetNudge: (cb: (deltaMs: number) => void): Promise<UnlistenFn> =>
    listen<number>("offset-nudge", (e) => cb(e.payload)),
};

export function sameQuery(a: TrackQuery | null | undefined, b: TrackQuery | null | undefined): boolean {
  if (!a || !b) return false;
  return a.title === b.title && a.artist === b.artist;
}

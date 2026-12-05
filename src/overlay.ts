// Mode Overlay: teks lirik mengambang + kontrol saat hover.
import {
  api,
  events,
  sameQuery,
  type MediaPayload,
  type RomajiMode,
  type TrackQuery,
  type TrackSettings,
} from "./api";
import { PlaybackClock } from "./clock";
import { effectivePosition, findLineIndex, parseLrc, type ParsedLrc } from "./lrc";
import { looksJapanese, toRomaji } from "./romaji";
import { checkForUpdate, installUpdate, type UpdateState } from "./updater";
import { listen } from "@tauri-apps/api/event";

const ROMAJI_LABEL: Record<RomajiMode, string> = {
  off: "Romaji: mati",
  below: "Romaji: + Jepang",
  only: "Romaji: saja",
};
const ROMAJI_NEXT: Record<RomajiMode, RomajiMode> = { off: "below", below: "only", only: "off" };
const FONT_KEY = "fl.fontScale";

interface OverlayState {
  media: MediaPayload | null;
  query: TrackQuery | null;
  lyrics: ParsedLrc | null;
  source: string;
  settings: TrackSettings;
  locked: boolean;
  status: string;
  lastIndex: number;
  japanese: boolean;
}

export function startOverlay(root: HTMLElement): void {
  document.body.classList.add("overlay-mode");
  root.innerHTML = `
    <div class="overlay">
      <div class="toolbar" data-tauri-drag-region>
        <span class="grip" data-tauri-drag-region title="Geser untuk memindahkan">⠿</span>
        <span class="track" data-tauri-drag-region></span>
        <span class="spacer" data-tauri-drag-region></span>
        <button data-act="earlier" title="Lirik terlalu cepat: mundurkan 0,5 dtk (Ctrl+Shift+←)">−0.5s</button>
        <span class="offset" title="Offset lagu ini"></span>
        <button data-act="later" title="Lirik terlambat: majukan 0,5 dtk (Ctrl+Shift+→)">+0.5s</button>
        <button data-act="romaji" title="Ganti mode romaji: mati → Jepang + romaji → hanya romaji (Ctrl+Shift+R)">Romaji</button>
        <button data-act="smaller" title="Perkecil teks">A−</button>
        <button data-act="bigger" title="Perbesar teks">A+</button>
        <button data-act="refresh" title="Cari ulang lirik online">⟳</button>
        <button data-act="editor" title="Editor lirik (Ctrl+Shift+E)">✎</button>
        <button data-act="update" class="update hidden" title="Pasang versi baru lalu restart">⬆ Update</button>
        <button data-act="lock" title="Kunci (click-through). Buka kunci: Ctrl+Shift+L atau menu tray">🔒</button>
      </div>
      <div class="lyrics">
        <div class="line current"></div>
        <div class="line romaji"></div>
        <div class="line next"></div>
      </div>
    </div>`;

  const $ = <T extends HTMLElement>(sel: string) => root.querySelector(sel) as T;
  const elTrack = $<HTMLSpanElement>(".track");
  const elOffset = $<HTMLSpanElement>(".offset");
  const elCurrent = $<HTMLDivElement>(".current");
  const elRomaji = $<HTMLDivElement>(".romaji");
  const elNext = $<HTMLDivElement>(".next");
  const btnRomaji = $<HTMLButtonElement>('[data-act="romaji"]');
  const btnUpdate = $<HTMLButtonElement>('[data-act="update"]');

  const clock = new PlaybackClock();
  const st: OverlayState = {
    media: null,
    query: null,
    lyrics: null,
    source: "",
    settings: { offsetMs: 0 },
    locked: false,
    status: "Menunggu lagu diputar…",
    lastIndex: -2,
    japanese: false,
  };
  let lookupSeq = 0;
  let mediaError: string | null = null;
  const waitingText = () =>
    mediaError ? `Menunggu lagu diputar…\n⚠ ${mediaError}` : "Menunggu lagu diputar…";
  let romajiSeq = 0;

  let fontScale = Number(localStorage.getItem(FONT_KEY) || "1") || 1;
  const applyFont = () => document.documentElement.style.setProperty("--font-scale", String(fontScale));
  applyFont();

  let romajiMode: RomajiMode = "off";
  const romajiEnabled = () => st.japanese && romajiMode !== "off";

  function renderMeta() {
    const q = st.query;
    elTrack.textContent = q ? `${q.artist ? q.artist + " — " : ""}${q.title}${st.source ? `  ·  ${st.source}` : ""}` : "";
    const o = st.settings.offsetMs;
    elOffset.textContent = `${o > 0 ? "+" : ""}${(o / 1000).toFixed(1)}s`;
    btnRomaji.textContent = ROMAJI_LABEL[romajiMode];
    btnRomaji.classList.toggle("active", romajiMode !== "off");
    btnRomaji.style.display = st.japanese ? "" : "none";
  }

  function showStatus(text: string) {
    st.status = text;
    st.lastIndex = -2;
    elCurrent.textContent = text;
    elCurrent.classList.add("status");
    elRomaji.textContent = "";
    elNext.textContent = "";
  }

  /** Tampilkan baris sekarang + berikutnya sesuai mode romaji. */
  async function renderRomaji(cur: string, next: string, nextSuffix: string) {
    const seq = ++romajiSeq;
    elRomaji.textContent = "";
    if (!romajiEnabled() || !cur) return;
    try {
      if (romajiMode === "below") {
        const r = await toRomaji(cur);
        if (seq === romajiSeq) elRomaji.textContent = r === cur ? "" : r;
      } else {
        const [rc, rn] = await Promise.all([toRomaji(cur), next ? toRomaji(next) : Promise.resolve("")]);
        if (seq !== romajiSeq) return;
        elCurrent.textContent = rc || "♪";
        elNext.textContent = rn + nextSuffix;
      }
    } catch (e) {
      console.error("romaji", e);
      if (seq === romajiSeq) elRomaji.textContent = "(kamus romaji gagal dimuat)";
    }
  }

  function tick() {
    requestAnimationFrame(tick);
    const ly = st.lyrics;
    if (!st.media || !ly || ly.lines.length === 0) return;
    const pos = clock.positionAt(performance.now());
    let idx: number;
    if (ly.synced) {
      idx = findLineIndex(ly.lines, effectivePosition(pos, ly.offsetMs, st.settings.offsetMs));
    } else {
      // Lirik belum tersinkron: perkiraan kasar berdasarkan proporsi durasi.
      const dur = st.media.query.durationMs || 0;
      idx = dur > 0 ? Math.min(ly.lines.length - 1, Math.floor((pos / dur) * ly.lines.length)) : 0;
    }
    if (idx === st.lastIndex) return;
    st.lastIndex = idx;
    const cur = idx >= 0 ? ly.lines[idx].text : "♪";
    let nextIdx = idx + 1;
    while (nextIdx < ly.lines.length && ly.lines[nextIdx].text === "") nextIdx++;
    const next = nextIdx < ly.lines.length ? ly.lines[nextIdx].text : "";
    elCurrent.classList.remove("status");
    elCurrent.textContent = cur || "♪";
    const nextSuffix = ly.synced ? "" : "  (belum tersinkron)";
    elNext.textContent = next + nextSuffix;
    elCurrent.classList.remove("pop");
    void elCurrent.offsetWidth; // restart animasi
    elCurrent.classList.add("pop");
    void renderRomaji(cur, next, nextSuffix);
  }

  async function loadLyrics(q: TrackQuery, forceOnline = false) {
    const seq = ++lookupSeq;
    st.lyrics = null;
    st.source = "";
    st.japanese = false;
    showStatus(forceOnline ? "Mencari ulang lirik online…" : "Mencari lirik…");
    try {
      const [res, settings] = await Promise.all([api.lookupLyrics(q, forceOnline), api.getTrackSettings(q)]);
      if (seq !== lookupSeq) return;
      st.settings = settings;
      if (res.status === "found") {
        st.lyrics = parseLrc(res.text);
        st.source = res.source === "custom" ? "custom" : res.source === "cache" ? "cache" : "online";
        st.japanese = looksJapanese(res.text);
        if (st.lyrics.lines.length === 0) showStatus("File lirik kosong. Buka editor (✎) untuk mengisi.");
        else st.lastIndex = -2;
      } else {
        const days = Math.ceil(res.retryAfterSecs / 86400);
        showStatus(`Lirik tidak ditemukan. Tambahkan lewat editor (✎). Cek online lagi dalam ${days} hari.`);
      }
    } catch (e) {
      if (seq !== lookupSeq) return;
      console.error(e);
      showStatus(`Gagal memuat lirik: ${String(e)}`);
    }
    renderMeta();
  }

  function onMedia(p: MediaPayload | null) {
    st.media = p;
    if (!p) {
      st.query = null;
      st.lyrics = null;
      st.source = "";
      lookupSeq++;
      renderMeta();
      showStatus(waitingText());
      return;
    }
    clock.update(
      { positionMs: p.positionMs, playing: p.playing, capturedAtMs: p.capturedAtMs, durationMs: p.query.durationMs },
      Date.now(),
      performance.now(),
    );
    st.lastIndex = -2;
    if (!sameQuery(st.query, p.query) || st.query?.durationMs !== p.query.durationMs) {
      st.query = p.query;
      renderMeta();
      void loadLyrics(p.query);
    }
  }

  let saveTimer: number | undefined;
  function changeOffset(delta: number) {
    if (!st.query) return;
    st.settings = { ...st.settings, offsetMs: st.settings.offsetMs + delta };
    st.lastIndex = -2;
    renderMeta();
    const q = st.query;
    const s = st.settings;
    window.clearTimeout(saveTimer);
    saveTimer = window.setTimeout(() => void api.saveTrackSettings(q, s).catch(console.error), 600);
  }

  root.querySelector(".toolbar")!.addEventListener("click", async (ev) => {
    const btn = (ev.target as HTMLElement).closest("button");
    if (!btn) return;
    switch (btn.dataset.act) {
      case "earlier":
        changeOffset(-500);
        break;
      case "later":
        changeOffset(500);
        break;
      case "romaji":
        await api.setRomajiMode(ROMAJI_NEXT[romajiMode]).catch(console.error);
        break;
      case "smaller":
        fontScale = Math.max(0.5, +(fontScale - 0.1).toFixed(2));
        localStorage.setItem(FONT_KEY, String(fontScale));
        applyFont();
        break;
      case "bigger":
        fontScale = Math.min(3, +(fontScale + 0.1).toFixed(2));
        localStorage.setItem(FONT_KEY, String(fontScale));
        applyFont();
        break;
      case "refresh":
        if (st.query) await loadLyrics(st.query, true);
        break;
      case "editor":
        await api.openEditor().catch(console.error);
        break;
      case "lock":
        await api.setLocked(true).catch(console.error);
        break;
      case "update":
        if (updateState.kind === "available") await installUpdate(renderUpdate);
        break;
    }
  });

  void events.onMedia(onMedia);
  const onMediaError = (err: string | null) => {
    mediaError = err;
    if (!st.media) showStatus(waitingText());
  };
  void events.onMediaStatus(onMediaError);
  void api.getMediaError().then(onMediaError);
  void events.onLyricsChanged((q) => {
    if (st.query && sameQuery(q, st.query)) void loadLyrics(st.query);
  });
  void events.onSettingsChanged((q, s) => {
    if (st.query && sameQuery(q, st.query)) {
      st.settings = s;
      st.lastIndex = -2;
      renderMeta();
    }
  });
  void events.onLockChanged((locked) => {
    st.locked = locked;
    document.body.classList.toggle("locked", locked);
  });
  void events.onOffsetNudge((d) => changeOffset(d));
  const onRomajiMode = (m: RomajiMode) => {
    romajiMode = m;
    st.lastIndex = -2;
    renderMeta();
    if (st.japanese && m !== "off") flash(`${ROMAJI_LABEL[m]} (memuat kamus pertama kali bisa beberapa detik)`);
    else if (!st.japanese && st.media) flash(`${ROMAJI_LABEL[m]} (berlaku untuk lirik Jepang)`);
  };
  void events.onRomajiMode(onRomajiMode);
  void api.getRomajiMode().then((m) => {
    romajiMode = m;
    renderMeta();
  });

  void api.getLocked().then((l) => {
    st.locked = l;
    document.body.classList.toggle("locked", l);
  });
  void api.getMediaState().then((p) => {
    if (p && !st.media) onMedia(p);
  });

  // ------------------------------------------------------------ auto-update
  let updateState: UpdateState = { kind: "idle" };
  let flashTimer: number | undefined;
  function flash(text: string) {
    // Tampilkan pesan sebentar di baris "next" tanpa mengganggu lirik.
    elNext.textContent = text;
    window.clearTimeout(flashTimer);
    flashTimer = window.setTimeout(() => (st.lastIndex = -2), 6000);
  }
  function renderUpdate(s: UpdateState) {
    updateState = s;
    btnUpdate.classList.toggle("hidden", !(s.kind === "available" || s.kind === "downloading"));
    if (s.kind === "available") {
      btnUpdate.textContent = `⬆ Update ${s.version}`;
      btnUpdate.title = s.notes ? `Versi ${s.version}:\n${s.notes}` : `Pasang versi ${s.version} lalu restart`;
    } else if (s.kind === "downloading") {
      btnUpdate.textContent = s.percent === null ? "Mengunduh…" : `Mengunduh ${s.percent}%`;
    }
  }
  async function runUpdateCheck(manual: boolean) {
    if (updateState.kind === "downloading") return;
    if (manual) flash("Mengecek update…");
    const s = await checkForUpdate();
    renderUpdate(s);
    if (s.kind === "available") flash(`Versi baru ${s.version} tersedia. Klik ⬆ Update di toolbar.`);
    else if (manual && s.kind === "none") flash("Anda sudah memakai versi terbaru.");
    else if (s.kind === "error") {
      console.warn("update check:", s.message);
      if (manual) flash(`Gagal cek update: ${s.message}`);
    }
  }
  void listen("check-update", () => void runUpdateCheck(true));
  window.setTimeout(() => void runUpdateCheck(false), 5000);
  window.setInterval(() => void runUpdateCheck(false), 6 * 60 * 60 * 1000);

  renderMeta();
  showStatus(st.status);
  requestAnimationFrame(tick);
}

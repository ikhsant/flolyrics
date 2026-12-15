// Mode Editor: tempel lirik, tap untuk sync waktu, simpan ke folder custom/.
import { api, events, sameQuery, type MediaPayload, type SearchCandidate, type TrackQuery } from "./api";
import { PlaybackClock } from "./clock";
import { formatTimeTag, linesForTapSync, parseLrc, serializeLrc, setOffsetTag, stripTimestamps, type LrcLine } from "./lrc";

function fmtDuration(secs: number | null): string {
  if (secs == null) return "?:??";
  return `${Math.floor(secs / 60)}:${String(secs % 60).padStart(2, "0")}`;
}

export function startEditor(root: HTMLElement, autoSearch = false): void {
  document.body.classList.add("editor-mode");
  root.innerHTML = `
    <div class="editor">
      <header>
        <div class="now">
          <div class="label">Lagu yang diputar</div>
          <div class="np-title">—</div>
          <div class="np-sub"></div>
        </div>
        <div class="pos" title="Posisi lagu saat ini">00:00.00</div>
      </header>

      <div class="banner hidden">
        Lagu berganti. <button data-act="follow">Muat lagu baru</button>
      </div>

      <section class="row">
        <label>Artis <input name="artist" /></label>
        <label>Judul <input name="title" /></label>
        <button data-act="search" class="primary" title="Cari di LRCLIB dengan artis dan/atau judul di atas, lalu pilih dari daftar">🔍 Cari</button>
      </section>
      <div class="results hidden">
        <div class="results-head">
          <span class="results-info"></span>
          <span class="spacer"></span>
          <button data-act="closeresults" title="Tutup daftar">✕</button>
        </div>
        <ul class="results-list"></ul>
      </div>
      <div class="hint">File disimpan sebagai <code class="key"></code> di folder <b>custom</b>. Lirik custom selalu diprioritaskan dan tidak pernah ditimpa otomatis.</div>

      <section class="row">
        <span class="source"></span>
        <span class="spacer"></span>
        <label class="offset-label" title="[offset:] — positif = lirik tampil lebih awal">Offset (ms) <input name="offset" type="number" step="100" value="0" /></label>
      </section>

      <textarea spellcheck="false" placeholder="Tempel lirik di sini (teks biasa atau format LRC)…"></textarea>

      <section class="row actions">
        <button data-act="tapstart" title="Mulai menandai waktu tiap baris sambil lagu diputar">▶ Mulai tap-sync</button>
        <button data-act="strip" title="Hapus semua timestamp">Hapus timestamp</button>
        <span class="spacer"></span>
        <button data-act="reset" title="Hapus lirik custom dan kembali ke versi online">Reset ke versi online</button>
        <button data-act="folder">Buka folder</button>
        <button data-act="save" class="primary">Simpan</button>
      </section>

      <div class="tapsync hidden">
        <div class="tap-head">
          <b>Tap-sync:</b> tekan <kbd>Spasi</kbd> / tombol TAP tepat saat baris mulai dinyanyikan.
          <kbd>Backspace</kbd> = undo, <kbd>Esc</kbd> = selesai.
        </div>
        <ol class="tap-lines"></ol>
        <div class="row">
          <button data-act="undo">↶ Undo</button>
          <button data-act="tap" class="primary big">TAP</button>
          <button data-act="tapdone">Selesai</button>
        </div>
      </div>

      <footer class="msg"></footer>
    </div>`;

  const $ = <T extends HTMLElement>(sel: string) => root.querySelector(sel) as T;
  const npTitle = $<HTMLDivElement>(".np-title");
  const npSub = $<HTMLDivElement>(".np-sub");
  const posEl = $<HTMLDivElement>(".pos");
  const banner = $<HTMLDivElement>(".banner");
  const inArtist = $<HTMLInputElement>('input[name="artist"]');
  const inTitle = $<HTMLInputElement>('input[name="title"]');
  const inOffset = $<HTMLInputElement>('input[name="offset"]');
  const keyEl = $<HTMLElement>(".key");
  const sourceEl = $<HTMLSpanElement>(".source");
  const textarea = $<HTMLTextAreaElement>("textarea");
  const tapBox = $<HTMLDivElement>(".tapsync");
  const tapList = $<HTMLOListElement>(".tap-lines");
  const msg = $<HTMLElement>(".msg");
  const resultsBox = $<HTMLDivElement>(".results");
  const resultsInfo = $<HTMLSpanElement>(".results-info");
  const resultsList = $<HTMLUListElement>(".results-list");
  let candidates: SearchCandidate[] = [];
  let searchSeq = 0;

  const clock = new PlaybackClock();
  let media: MediaPayload | null = null;
  /** Lagu yang sedang diedit (kunci penyimpanan). */
  let target: TrackQuery | null = null;
  let tap: { lines: string[]; times: number[] } | null = null;

  const say = (text: string, kind: "ok" | "err" | "" = "") => {
    msg.textContent = text;
    msg.className = `msg ${kind}`;
  };

  function keyOf(q: TrackQuery) {
    return `${q.artist ? q.artist + " - " : ""}${q.title}.lrc`;
  }

  function renderNow() {
    if (!media) {
      npTitle.textContent = "Tidak ada lagu yang diputar";
      npSub.textContent = "Putar lagu di Spotify / YouTube / dll. Anda tetap bisa menulis lirik di bawah.";
      return;
    }
    npTitle.textContent = `${media.query.artist} — ${media.query.title}`;
    npSub.textContent = `Asli: "${media.rawTitle}" oleh "${media.rawArtist}" · ${media.sourceApp || "?"} · ${media.playing ? "▶ diputar" : "⏸ jeda"}`;
    banner.classList.toggle("hidden", !target || sameQuery(target, media.query));
  }

  function renderResults() {
    resultsList.innerHTML = "";
    candidates.forEach((c, i) => {
      const li = document.createElement("li");
      const info = document.createElement("div");
      info.className = "cand-info";
      const name = document.createElement("div");
      name.className = "cand-name";
      name.textContent = `${c.artistName} — ${c.trackName}`;
      const meta = document.createElement("div");
      meta.className = "cand-meta";
      const tags = [
        c.albumName,
        fmtDuration(c.durationSecs),
        c.instrumental ? "instrumental" : c.synced ? "tersinkron" : "teks biasa",
      ].filter(Boolean);
      meta.textContent = tags.join(" · ");
      if (c.durationMatch) {
        const ok = document.createElement("span");
        ok.className = "cand-ok";
        ok.textContent = " ✓ durasi cocok";
        meta.appendChild(ok);
      }
      const preview = document.createElement("div");
      preview.className = "cand-preview";
      preview.textContent = stripTimestamps(c.text).split("\n").filter((l) => l.trim()).slice(0, 2).join(" / ");
      info.append(name, meta, preview);
      const view = document.createElement("button");
      view.dataset.act = "viewcand";
      view.dataset.idx = String(i);
      view.textContent = "Lihat";
      view.title = "Tampilkan di kotak teks untuk diedit (belum dipakai)";
      const use = document.createElement("button");
      use.dataset.act = "usecand";
      use.dataset.idx = String(i);
      use.className = "primary";
      use.textContent = "Pakai";
      use.title = "Pakai lirik ini untuk lagu yang sedang diedit";
      li.append(info, view, use);
      resultsList.appendChild(li);
    });
  }

  async function runSearch() {
    const artist = inArtist.value.trim();
    const title = inTitle.value.trim();
    if (!artist && !title) return say("Isi artis atau judul dulu.", "err");
    const seq = ++searchSeq;
    resultsBox.classList.remove("hidden");
    resultsInfo.textContent = "Mencari di LRCLIB…";
    resultsList.innerHTML = "";
    say("");
    try {
      const res = await api.searchCandidates(artist, title, target?.durationMs ?? media?.query.durationMs ?? null);
      if (seq !== searchSeq) return;
      candidates = res;
      const dur = target?.durationMs ?? media?.query.durationMs;
      resultsInfo.textContent = res.length
        ? `${res.length} hasil. Lagu yang diputar: ${dur ? fmtDuration(Math.round(dur / 1000)) : "durasi tidak diketahui"}.`
        : "Tidak ada hasil. Coba kata kunci lain (mis. hanya judul, atau nama artis dalam huruf latin).";
      renderResults();
    } catch (e) {
      if (seq !== searchSeq) return;
      resultsInfo.textContent = `Gagal mencari: ${String(e)}`;
    }
  }

  async function useCandidate(c: SearchCandidate) {
    if (!target) {
      textarea.value = c.text;
      return say("Tidak ada lagu yang diputar. Lirik ditaruh di kotak teks, isi artis/judul lalu klik Simpan.", "err");
    }
    try {
      const r = await api.useOnlineLyrics(target, c.text);
      textarea.value = r.text;
      inOffset.value = String(parseLrc(r.text).offsetMs);
      sourceEl.textContent = `Sumber: ${r.source}${r.source === "custom" ? " (editan Anda)" : ""} — ${r.path}`;
      say(
        r.source === "custom"
          ? "Disimpan sebagai versi online, tapi lagu ini punya lirik custom yang tetap dipakai. Klik 'Reset ke versi online' untuk memakai pilihan ini."
          : `Dipakai: ${c.artistName} — ${c.trackName}. Jika timing meleset, geser dengan −0.5s / +0.5s di overlay.`,
        "ok",
      );
    } catch (e) {
      say(`Gagal memakai lirik: ${String(e)}`, "err");
    }
  }

  async function openSearchForCurrent() {
    if (media && (!target || !sameQuery(target, media.query))) await loadTarget(media.query);
    inTitle.focus();
    await runSearch();
  }

  async function loadTarget(q: TrackQuery) {
    target = q;
    inArtist.value = q.artist;
    inTitle.value = q.title;
    keyEl.textContent = keyOf(q);
    banner.classList.add("hidden");
    say("Memuat…");
    try {
      const res = await api.lookupLyrics(q, false);
      if (res.status === "found") {
        const parsed = parseLrc(res.text);
        inOffset.value = String(parsed.offsetMs);
        textarea.value = res.text;
        sourceEl.textContent = `Sumber: ${res.source}${res.source === "custom" ? " (editan Anda)" : ""} — ${res.path}`;
        say("");
      } else {
        textarea.value = "";
        inOffset.value = "0";
        sourceEl.textContent = "Belum ada lirik untuk lagu ini.";
        say("Tempel lirik lalu gunakan tap-sync, atau klik 🔍 Cari untuk memilih dari daftar LRCLIB.");
      }
    } catch (e) {
      say(`Gagal memuat: ${String(e)}`, "err");
    }
  }

  function onMedia(p: MediaPayload | null) {
    media = p;
    if (p) {
      clock.update(
        { positionMs: p.positionMs, playing: p.playing, capturedAtMs: p.capturedAtMs, durationMs: p.query.durationMs },
        Date.now(),
        performance.now(),
      );
      if (!target) void loadTarget(p.query);
    }
    renderNow();
  }

  function currentPos() {
    return clock.positionAt(performance.now());
  }

  function tickPos() {
    requestAnimationFrame(tickPos);
    posEl.textContent = formatTimeTag(currentPos()).slice(1, -1);
  }

  // ------------------------------------------------------------ tap-sync
  function renderTap() {
    if (!tap) return;
    tapList.innerHTML = "";
    const cur = tap.times.length;
    tap.lines.forEach((line, i) => {
      const li = document.createElement("li");
      li.textContent = `${i < cur ? formatTimeTag(tap!.times[i]) + " " : ""}${line}`;
      if (i === cur) li.className = "cur";
      else if (i < cur) li.className = "done";
      tapList.appendChild(li);
    });
    tapList.querySelector(".cur")?.scrollIntoView({ block: "center" });
  }

  function startTap() {
    const lines = linesForTapSync(textarea.value);
    if (lines.length === 0) {
      say("Tempel liriknya dulu di kotak teks.", "err");
      return;
    }
    if (!media) say("Tidak ada lagu yang diputar — waktu akan diambil dari posisi 0.", "err");
    tap = { lines, times: [] };
    tapBox.classList.remove("hidden");
    renderTap();
  }

  function doTap() {
    if (!tap) return;
    if (tap.times.length >= tap.lines.length) return finishTap();
    const now = Math.round(currentPos());
    const prev = tap.times[tap.times.length - 1] ?? -1;
    tap.times.push(Math.max(now, prev + 1));
    renderTap();
    if (tap.times.length === tap.lines.length) finishTap();
  }

  function undoTap() {
    if (!tap) return;
    tap.times.pop();
    renderTap();
  }

  function finishTap() {
    if (!tap) return;
    const out: LrcLine[] = tap.times.map((t, i) => ({ timeMs: t, text: tap!.lines[i] }));
    const rest = tap.lines.slice(tap.times.length);
    let text = serializeLrc(out);
    if (rest.length) text += rest.join("\n") + "\n";
    textarea.value = setOffsetTag(text, Number(inOffset.value) || 0);
    tap = null;
    tapBox.classList.add("hidden");
    say(
      rest.length
        ? `Tap-sync dihentikan: ${out.length} baris punya waktu, ${rest.length} belum. Klik Simpan bila sudah oke.`
        : "Tap-sync selesai. Klik Simpan untuk menyimpan ke custom.",
      "ok",
    );
  }

  window.addEventListener("keydown", (ev) => {
    if (!tap) return;
    if (ev.code === "Space") {
      ev.preventDefault();
      // Cegah tombol yang sedang fokus ikut ter-klik oleh Spasi (double tap).
      (document.activeElement as HTMLElement | null)?.blur();
      doTap();
    } else if (ev.code === "Backspace") {
      ev.preventDefault();
      undoTap();
    } else if (ev.code === "Escape") {
      ev.preventDefault();
      finishTap();
    }
  });

  // ------------------------------------------------------------ actions
  root.addEventListener("click", async (ev) => {
    const btn = (ev.target as HTMLElement).closest("button");
    if (!btn) return;
    switch (btn.dataset.act) {
      case "follow":
        if (media) await loadTarget(media.query);
        break;
      case "search":
        await runSearch();
        break;
      case "closeresults":
        searchSeq++;
        resultsBox.classList.add("hidden");
        break;
      case "viewcand": {
        const c = candidates[Number(btn.dataset.idx)];
        if (c) {
          textarea.value = c.text;
          say("Lirik ditampilkan di kotak teks. Klik 'Pakai' untuk memakainya, atau edit lalu Simpan sebagai custom.");
        }
        break;
      }
      case "usecand": {
        const c = candidates[Number(btn.dataset.idx)];
        if (c) await useCandidate(c);
        break;
      }
      case "strip":
        textarea.value = stripTimestamps(textarea.value);
        break;
      case "tapstart":
        startTap();
        break;
      case "tap":
        doTap();
        break;
      case "undo":
        undoTap();
        break;
      case "tapdone":
        finishTap();
        break;
      case "save": {
        if (!target) {
          const title = inTitle.value.trim();
          if (!title) return say("Isi judul dulu.", "err");
          target = { artist: inArtist.value.trim(), title };
        }
        const text = setOffsetTag(textarea.value, Number(inOffset.value) || 0);
        textarea.value = text;
        try {
          const path = await api.saveCustomLyrics(target, text);
          sourceEl.textContent = `Sumber: custom (editan Anda) — ${path}`;
          say("Tersimpan ke custom. Overlay sudah memakai lirik ini.", "ok");
        } catch (e) {
          say(`Gagal menyimpan: ${String(e)}`, "err");
        }
        break;
      }
      case "reset":
        if (!target) return;
        try {
          const removed = await api.deleteCustomLyrics(target);
          await loadTarget(target);
          say(removed ? "Lirik custom dihapus. Kembali ke versi online." : "Belum ada lirik custom untuk lagu ini.", "ok");
        } catch (e) {
          say(`Gagal reset: ${String(e)}`, "err");
        }
        break;
      case "folder":
        await api.openLyricsFolder().catch((e) => say(String(e), "err"));
        break;
    }
  });

  void events.onMedia(onMedia);
  void events.onOpenSearch(() => void openSearchForCurrent());
  void api.getMediaState().then(async (p) => {
    if (!media) onMedia(p);
    if (autoSearch) await openSearchForCurrent();
  });
  for (const input of [inArtist, inTitle]) {
    input.addEventListener("keydown", (ev) => {
      if (ev.key === "Enter") {
        ev.preventDefault();
        void runSearch();
      }
    });
  }
  renderNow();
  requestAnimationFrame(tickPos);
}

# Floating Lyric

Aplikasi desktop (Tauri v2) yang menampilkan **lirik mengambang** di atas semua jendela,
tersinkron dengan lagu yang sedang diputar di Spotify, YouTube (browser), dan pemutar lain.

```
OS Media Session (Windows SMTC / macOS Spotify+Music)
   └─▶ Backend Rust: bersihkan judul → custom/ → cache/ → LRCLIB → push event ke frontend
         └─▶ Frontend WebView: parser LRC + interpolasi posisi → Overlay / Editor (+ romaji)
```

## Fitur

- **Deteksi lagu otomatis**
  - Windows: System Media Transport Controls (Spotify, Chrome/Edge/YouTube, Windows Media Player, dll.).
  - macOS: Spotify & Apple Music lewat AppleScript (lihat [Batasan](#batasan)).
  - Linux: `playerctl` (MPRIS), terutama untuk pengembangan.
- **Pembersih judul**: membuang `(Official MV)`, `[Lyrics]`, `【MV】`, `(Remastered 2011)`, `feat./ft.`,
  `- Topic`, `VEVO`, `| Official Video`, memecah `Artis - Judul` dari YouTube, dan pola Jepang `ARTIS「JUDUL」`.
- **Penyimpanan lokal** sehingga lirik tidak diunduh ulang:
  - `custom/` untuk lirik buatan/editan Anda. Prioritas tertinggi, tidak pernah ditimpa otomatis.
  - `cache/` untuk hasil LRCLIB. Boleh dihapus, nanti diunduh lagi.
  - `notfound/` berisi penanda "tidak ditemukan", sehingga API baru dicoba lagi setelah 7 hari.
  - `settings/` menyimpan offset & setting romaji per lagu.
- **LRCLIB**: `/api/get` dengan durasi lagu, fallback ke `/api/search` (memilih yang punya lirik tersinkron dengan durasi terdekat).
- **Overlay**: frameless, transparan, always-on-top, bisa digeser, ukuran teks bisa diatur, offset ±0,5 dtk per lagu.
- **Kunci click-through**: klik tembus ke aplikasi di belakangnya. Buka kunci lewat **Ctrl+Shift+L** atau **menu tray**.
- **Editor**: tempel lirik, **tap-sync** (tekan Spasi tiap baris mulai), offset `[offset:]`, cari manual di LRCLIB,
  simpan ke `custom/`, "Reset ke versi online".
- **Romaji** (opsional) untuk lirik Jepang memakai Kuroshiro. Kamus (~18 MB) hanya dimuat saat dibutuhkan.

## Shortcut global

| Shortcut (macOS: Cmd sebagai ganti Ctrl) | Fungsi |
| --- | --- |
| `Ctrl+Shift+L` | Kunci / buka kunci overlay (click-through) |
| `Ctrl+Shift+H` | Tampilkan / sembunyikan overlay |
| `Ctrl+Shift+E` | Buka editor lirik |
| `Ctrl+Shift+←` / `→` | Offset lirik −0,5 / +0,5 dtk |

Semua juga tersedia di ikon tray.

## Lokasi file

Folder data (bisa dibuka dari tray → *Buka folder lirik*):

- Windows: `%APPDATA%\com.ikhsant.floatinglyric\lyrics\`
- macOS: `~/Library/Application Support/com.ikhsant.floatinglyric/lyrics/`
- Linux: `~/.local/share/com.ikhsant.floatinglyric/lyrics/`

Nama file: `Artis - Judul.lrc` (karakter ilegal seperti `/ : ? *` diganti `_`).
Jika ada dua versi lagu dengan judul sama tetapi durasi berbeda, cache memakai `Artis - Judul (213s).lrc`.
Anda bisa menaruh file `.lrc` sendiri di `custom/` dan file itu langsung dipakai.

## Menjalankan

Prasyarat: [Rust](https://rustup.rs) stabil, Node.js 20+, dan
[prasyarat Tauri](https://v2.tauri.app/start/prerequisites/) untuk OS Anda
(Windows: WebView2 + MSVC Build Tools).

```bash
npm install          # juga menyalin kamus romaji ke public/dict
npm run tauri dev    # mode pengembangan
npm run tauri build  # installer di src-tauri/target/release/bundle/
```

## Pengujian

```bash
npm test                                    # parser LRC, interpolasi posisi, deteksi Jepang (vitest)
npm run typecheck
cd src-tauri && cargo test                  # pembersih judul, urutan lookup, cache, LRCLIB, deteksi perubahan media
cd src-tauri && cargo clippy --all-targets -- -D warnings
```

## Batasan

- **macOS 15.4+** membatasi akses "Now Playing" (MediaRemote) untuk app pihak ketiga. Versi ini memakai
  AppleScript sehingga hanya **Spotify** dan **Apple Music** yang terbaca di macOS; YouTube di browser belum.
  Saat pertama jalan, macOS akan meminta izin *Automation*.
- Posisi dari **browser** (YouTube) kadang tidak akurat atau 0. Pakai tombol / shortcut offset.
- Always-on-top **tidak** tampil di atas game yang berjalan *exclusive fullscreen* (pakai *borderless windowed*).
- Di Linux, transparansi butuh compositor.
- Pembacaan kanji oleh romaji kadang meleset. Edit liriknya di editor bila perlu.

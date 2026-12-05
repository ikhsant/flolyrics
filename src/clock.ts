// Interpolasi posisi lagu.
//
// Backend hanya mengirim event saat ada perubahan (ganti lagu, play/pause, seek)
// atau resync berkala. Di antaranya, posisi dihitung sendiri:
//   posisi = posisi_terakhir + (waktu_sekarang - waktu_update)   (selama Play)
//
// Koreksi kecil dari resync (mis. Now Playing browser yang sedikit tertinggal)
// TIDAK diterapkan dengan melompat, melainkan "slew" halus selama SLEW_MS, sehingga
// posisi tidak pernah mundur dan baris lirik tidak berkedip bolak-balik.

export interface ClockUpdate {
  positionMs: number;
  playing: boolean;
  /** Waktu (unix ms) saat positionMs diambil di backend. */
  capturedAtMs: number;
  durationMs?: number | null;
}

/** Selisih di bawah ini dianggap jitter (dihaluskan), di atasnya dianggap seek (lompat). */
export const SMOOTH_THRESHOLD_MS = 1500;
/** Lama penyesuaian halus. Laju minimum = 1 - 1500/3000 = 0,5x, jadi posisi tetap maju. */
export const SLEW_MS = 3000;

export class PlaybackClock {
  private basePos = 0;
  private baseMono = 0;
  private playing = false;
  private durationMs: number | null = null;
  /** Koreksi yang sedang diterapkan bertahap. */
  private drift = 0;

  /**
   * @param wallNow waktu dinding sekarang (Date.now())
   * @param monoNow waktu monotonic sekarang (performance.now())
   * @param continuous true jika update ini untuk lagu yang sama (boleh dihaluskan)
   */
  update(u: ClockUpdate, wallNow: number, monoNow: number, continuous = false): void {
    // Kompensasi jeda kecil antara backend mengambil posisi dan event diterima.
    // Dibatasi 0..2 dtk supaya perbedaan jam / event yang tertunda tidak membuat lompatan besar.
    const lag = u.playing ? Math.min(Math.max(wallNow - u.capturedAtMs, 0), 2000) : 0;
    const target = Math.max(0, u.positionMs + lag);
    const duration = u.durationMs && u.durationMs > 0 ? u.durationMs : null;

    if (continuous && this.playing && u.playing) {
      const predicted = this.positionAt(monoNow);
      const diff = target - predicted;
      if (Math.abs(diff) < SMOOTH_THRESHOLD_MS) {
        this.basePos = predicted;
        this.baseMono = monoNow;
        this.drift = diff;
        this.durationMs = duration;
        return;
      }
    }
    this.basePos = target;
    this.baseMono = monoNow;
    this.playing = u.playing;
    this.durationMs = duration;
    this.drift = 0;
  }

  isPlaying(): boolean {
    return this.playing;
  }

  positionAt(monoNow: number): number {
    const elapsed = this.playing ? Math.max(0, monoNow - this.baseMono) : 0;
    const correction = this.drift * Math.min(1, elapsed / SLEW_MS);
    let pos = this.basePos + elapsed + correction;
    if (this.durationMs !== null) pos = Math.min(pos, this.durationMs);
    return Math.max(0, pos);
  }
}

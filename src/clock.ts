// Interpolasi posisi lagu.
//
// Backend hanya mengirim event saat ada perubahan (ganti lagu, play/pause, seek)
// atau resync berkala. Di antaranya, posisi dihitung sendiri:
//   posisi = posisi_terakhir + (waktu_sekarang - waktu_update)   (selama Play)

export interface ClockUpdate {
  positionMs: number;
  playing: boolean;
  /** Waktu (unix ms) saat positionMs diambil di backend. */
  capturedAtMs: number;
  durationMs?: number | null;
}

export class PlaybackClock {
  private basePos = 0;
  private baseMono = 0;
  private playing = false;
  private durationMs: number | null = null;

  /**
   * @param wallNow waktu dinding sekarang (Date.now())
   * @param monoNow waktu monotonic sekarang (performance.now())
   */
  update(u: ClockUpdate, wallNow: number, monoNow: number): void {
    // Kompensasi jeda kecil antara backend mengambil posisi dan event diterima.
    // Dibatasi 0..2 dtk supaya perbedaan jam / event yang tertunda tidak membuat lompatan besar.
    const lag = u.playing ? Math.min(Math.max(wallNow - u.capturedAtMs, 0), 2000) : 0;
    this.basePos = Math.max(0, u.positionMs + lag);
    this.baseMono = monoNow;
    this.playing = u.playing;
    this.durationMs = u.durationMs && u.durationMs > 0 ? u.durationMs : null;
  }

  isPlaying(): boolean {
    return this.playing;
  }

  positionAt(monoNow: number): number {
    let pos = this.basePos + (this.playing ? Math.max(0, monoNow - this.baseMono) : 0);
    if (this.durationMs !== null) pos = Math.min(pos, this.durationMs);
    return pos;
  }
}

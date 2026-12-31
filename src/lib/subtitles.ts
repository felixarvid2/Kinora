/** Codec names used by libmpv, FFmpeg and Matroska. Keep in sync with
 * kinora_cast::bitmap_subtitle so these never take the plain-text path. */
export function pictureSubtitle(codec?: string | null) {
  return /^(hdmv_pgs_subtitle|pgssub|pgs|s_hdmv\/pgs|dvd_subtitle|dvdsub|vobsub|s_vobsub|dvb_subtitle|dvbsub|s_dvbsub|xsub)$/i.test(codec ?? "");
}

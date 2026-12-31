// Included only by the two ignored media fixture tests. Count process
// launch and actual decode, not just receipt of a playlist or header.
async fn measure_frame(url: &str, seek: bool) {
    let url = url.to_owned();
    let output = tokio::task::spawn_blocking(move || {
        std::process::Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-xerror",
                "-rw_timeout",
                "15000000",
                "-ss",
                if seek { "1740" } else { "0" },
                "-i",
                &url,
                "-map",
                "0:v",
                "-frames:v",
                "1",
                "-vf",
                "crop=16:16:16:24",
                "-pix_fmt",
                "gray",
                "-f",
                "rawvideo",
                "-",
            ])
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout.len(), 256);
    if seek {
        assert!(output.stdout.iter().all(|v| *v >= 243));
    }
}

fn report_frames(name: &str, mut ms: Vec<u128>, limit: u128) {
    assert_eq!(ms.len(), 20);
    println!("{name} ms={ms:?}");
    ms.sort_unstable();
    println!(
        "{name} n=20 median={} p95={} max={} over={}",
        (ms[9] + ms[10]) / 2,
        ms[18],
        ms[19],
        ms.iter().filter(|&&v| v >= limit).count()
    );
    assert!(ms[18] < limit);
}

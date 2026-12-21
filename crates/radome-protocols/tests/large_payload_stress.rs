//! Stress test validating Milestone 1 SLO:
//! 100 MiB JSON payload spilled to disk with O(1) line-range reads and low memory overhead.
//!
//! Run explicitly with:
//! `cargo test -p radome-protocols --test large_payload_stress -- --ignored --nocapture`

use std::fmt::Write as _;
use std::io::Write as _;
use std::time::Instant;

use radome_protocols::{HttpEngine, HttpRequestInput, PayloadStorage};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

#[tokio::test]
#[ignore = "100 MiB stress test; run explicitly with -- --ignored"]
async fn large_payload_100mb_spill_and_seek() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    // 1,100,000 lines * ~104 bytes ≈ 114 MB (well above the 100 MiB = 104,857,600 byte target).
    let total_lines = 1_100_000usize;
    let sample_suffix = "x".repeat(80);
    let first_line = format!("{{\"i\":0,\"data\":\"{sample_suffix}\"}}\n");
    let expected_approx_len = total_lines * first_line.len();

    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut req_buf = vec![0u8; 2048];
        let _ = socket.read(&mut req_buf).await.unwrap();

        let header =
            "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nConnection: close\r\n\r\n";
        socket.write_all(header.as_bytes()).await.unwrap();

        // Stream in ~64 KiB batches so the server itself does not hold 100 MiB in RAM.
        let mut batch = String::with_capacity(65_536);
        for i in 0..total_lines {
            let _ = writeln!(batch, "{{\"i\":{i},\"data\":\"{sample_suffix}\"}}");
            if batch.len() >= 64 * 1024 {
                socket.write_all(batch.as_bytes()).await.unwrap();
                batch.clear();
            }
        }
        if !batch.is_empty() {
            socket.write_all(batch.as_bytes()).await.unwrap();
        }
        socket.shutdown().await.unwrap();
    });

    let dir = tempfile::tempdir().unwrap();
    let spill_dir = dir.path().join("spill");
    std::fs::create_dir(&spill_dir).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&spill_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let engine = HttpEngine::new(spill_dir).unwrap();

    let started = Instant::now();
    let result = engine
        .execute(&HttpRequestInput {
            method: "GET".to_owned(),
            url: format!("http://{addr}/100mb"),
            headers: Vec::new(),
            body: None,
            max_redirects: 0,
        })
        .await
        .unwrap();

    server.await.unwrap();

    assert_eq!(result.status, 200);
    assert_eq!(result.total_lines, total_lines);
    assert!(
        result.total_bytes >= 100 * 1024 * 1024,
        "expected >= 100 MiB (approx {expected_approx_len})"
    );
    assert!(matches!(result.payload, PayloadStorage::SpilledFile { .. }));

    let seek_start = Instant::now();
    let tail_bytes = result.read_line_range(total_lines - 5, 5).unwrap();
    let seek_ms = seek_start.elapsed().as_secs_f64() * 1000.0;
    let tail_text = String::from_utf8(tail_bytes).unwrap();

    let last_index = total_lines - 1;
    assert!(tail_text.contains(&format!("\"i\":{last_index}")));
    assert!(
        seek_ms < 50.0,
        "expected O(1) tail seek under 50ms, got {seek_ms:.2}ms"
    );

    let elapsed = started.elapsed();
    let mut stderr = std::io::stderr().lock();
    let _ = writeln!(
        stderr,
        "radome stress: total_bytes={} total_lines={} seek_ms={seek_ms:.3} elapsed_ms={:.1}",
        result.total_bytes,
        result.total_lines,
        elapsed.as_secs_f64() * 1000.0
    );
}

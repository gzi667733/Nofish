use super::*;
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    time::Duration,
};

#[test]
fn winhttp_negotiates_and_reads_compressed_forecasts() {
    // 回环服务模拟两种压缩响应，测试不需要真实城市和外部网络。
    let gzip: &[u8] = &[
        31, 139, 8, 0, 0, 0, 0, 0, 2, 10, 171, 86, 42, 73, 45, 46, 81, 178, 50, 49, 170, 5, 0, 204,
        126, 106, 65, 11, 0, 0, 0,
    ];
    let deflate: &[u8] = &[
        120, 156, 171, 86, 42, 73, 45, 46, 81, 178, 50, 49, 170, 5, 0, 22, 208, 3, 157,
    ];
    for (encoding, body) in [
        ("gzip", gzip),
        ("deflate", deflate),
        ("deflate", &deflate[2..deflate.len() - 4]),
        ("", b"{\"test\":42}".as_slice()),
    ] {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut headers = String::new();
            let mut input = BufReader::new(&stream);
            while !headers.ends_with("\r\n\r\n") {
                assert!(input.read_line(&mut headers).unwrap() > 0);
            }
            let coding = if encoding.is_empty() {
                String::new()
            } else {
                format!("Content-Encoding: {encoding}\r\n")
            };
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n{coding}Content-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
            stream.write_all(body).unwrap();
            headers.to_ascii_lowercase()
        });
        let response = unsafe {
            let session = Http::open(WinHttpOpen(
                wide("Nofish-Test").as_ptr(),
                WINHTTP_ACCESS_TYPE_NO_PROXY,
                null(),
                null(),
                0,
            ))
            .unwrap();
            WinHttpSetTimeouts(session.0, 2000, 2000, 2000, 5000);
            let conn = Http::open(WinHttpConnect(
                session.0,
                wide("127.0.0.1").as_ptr(),
                port,
                0,
            ))
            .unwrap();
            let req = Http::open(WinHttpOpenRequest(
                conn.0,
                wide("GET").as_ptr(),
                wide("/test").as_ptr(),
                null(),
                null(),
                null(),
                0,
            ))
            .unwrap();
            send(&req, "Thu, 31 Dec 2026 15:00:00 GMT").expect("解压失败")
        };
        let headers = worker.join().unwrap();
        let accepted = headers
            .lines()
            .find(|h| h.starts_with("accept-encoding:"))
            .unwrap();
        assert!(accepted.contains("gzip") && accepted.contains("deflate"));
        assert!(headers.contains("if-modified-since: thu, 31 dec 2026 15:00:00 gmt"));
        let Body::Forecast(forecast) = response.body else {
            panic!("无法解开 {encoding} 响应")
        };
        assert_eq!(forecast["test"], 42);
    }
}

#[test]
fn reject_unsupported_damaged_or_oversized_forecast() {
    use flate2::{Compression, write::GzEncoder};
    assert!(decode("br", b"{}").is_none());
    assert!(decode("gzip", b"invalid").is_none());
    let mut compressed = GzEncoder::new(Vec::new(), Compression::fast());
    compressed.write_all(&vec![b' '; MAX_BODY]).unwrap();
    compressed.write_all(b"{}").unwrap();
    assert!(decode("gzip", &compressed.finish().unwrap()).is_none());
}

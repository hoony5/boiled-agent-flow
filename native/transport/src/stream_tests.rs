use super::*;
use serde_json::json;
use std::{hint::black_box, io::Cursor};

struct LegacyStream<R> {
    reader: BufReader<R>,
    line: Vec<u8>,
    deadline: Option<Instant>,
}
fn old<R: Read>(r: R, cap: usize) -> LegacyStream<R> {
    LegacyStream {
        reader: BufReader::with_capacity(cap, r),
        line: Vec::new(),
        deadline: None,
    }
}
fn new<R: Read>(r: R, cap: usize) -> Stream<R> {
    Stream {
        reader: BufReader::with_capacity(cap, r),
        pending: 0,
        line: Vec::new(),
        deadline: None,
    }
}

#[test]
fn borrowed_and_spanning_lines_match_old_path() {
    for bytes in [
        b"".as_slice(),
        b"abc",
        b"\n\n",
        b"abc\r\nz\nlast",
        b"data: [DONE]\n\ninvalid\n",
        &[b'a'; 16385],
    ] {
        for cap in [1, 3, 8, 64, 8192] {
            let mut a = old(Cursor::new(bytes), cap);
            let mut b = new(Cursor::new(bytes), cap);
            loop {
                let x = a.line().map(|v| v.map(<[u8]>::to_vec));
                let y = b.line().map(|v| v.map(<[u8]>::to_vec));
                assert_eq!(x, y);
                if !matches!(x, Ok(Some(_))) {
                    break;
                }
            }
        }
    }
    let mut raw = vec![b'x'; MAX_SSE_LINE_BYTES];
    for extra in [false, true] {
        let mut a = old(Cursor::new(&raw), 8192);
        let mut b = new(Cursor::new(&raw), 8192);
        let x = a.line().map(|v| v.map(|v| v.len()));
        let y = b.line().map(|v| v.map(|v| v.len()));
        assert_eq!(x, y);
        if !extra {
            raw.push(b'x');
        }
    }
}
struct InterruptedOnce<'a> {
    bytes: &'a [u8],
    interrupted: bool,
    read_count: usize,
}
impl Read for InterruptedOnce<'_> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        self.read_count += 1;
        if !self.interrupted {
            self.interrupted = true;
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        self.bytes.read(out)
    }
}
#[test]
fn interrupted_reads_and_done_boundary() {
    let bytes=b"data: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\"}}\n\ndata: [DONE]\n\ninvalid\n";
    let make = || InterruptedOnce {
        bytes,
        interrupted: false,
        read_count: 0,
    };
    let expected = sse::consume(&mut old(make(), 8), || Ok(0.0)).unwrap();
    assert_eq!(
        sse::consume(&mut new(make(), 8), || Ok(0.0)).unwrap(),
        expected
    );
    let mut a = old(Cursor::new(b"\n"), 8);
    let mut b = new(Cursor::new(b"\n"), 8);
    let deadline = Some(Instant::now());
    a.deadline = deadline;
    b.deadline = deadline;
    assert_eq!(a.line().unwrap_err(), b.line().unwrap_err());
}

fn stats(mut v: Vec<f64>) -> Value {
    v.sort_by(f64::total_cmp);
    json!({"p50_ms":v[v.len()/2],"p95_ms":v[(v.len()*95).div_ceil(100)-1],"samples_ms":v})
}
#[test]
#[ignore = "manual SSE buffered transport benchmark"]
fn borrowed_line_comparison() {
    let mut cases = Vec::new();
    for (n, size, cap) in [
        (50_000, 32, 8192),
        (10_000, 2048, 8192),
        (1000, 16384, 8192),
    ] {
        let mut bytes = Vec::new();
        let payload = "x".repeat(size);
        for i in 0..n {
            bytes.extend_from_slice(format!("data: {{\"type\":\"response.output_text.delta\",\"sequence_number\":{i},\"delta\":\"{payload}\"}}\n\n").as_bytes());
        }
        bytes.extend_from_slice(b"data: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\"}}\n\ndata: [DONE]\n\n");
        let expected = sse::consume(&mut old(Cursor::new(&bytes), cap), || Ok(0.0)).unwrap();
        assert_eq!(
            sse::consume(&mut new(Cursor::new(&bytes), cap), || Ok(0.0)).unwrap(),
            expected
        );
        let mut line_times = [vec![], vec![]];
        let mut full_times = [vec![], vec![]];
        for i in 0..13 {
            for arm in if i % 2 == 0 { [0, 1] } else { [1, 0] } {
                let t = Instant::now();
                let mut len = 0usize;
                if arm == 0 {
                    let mut stream = old(Cursor::new(&bytes), cap);
                    while let Some(line) = stream.line().unwrap() {
                        len += black_box(line).len();
                    }
                } else {
                    let mut stream = new(Cursor::new(&bytes), cap);
                    while let Some(line) = stream.line().unwrap() {
                        len += black_box(line).len();
                    }
                }
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                assert_eq!(len, bytes.len());
                if i >= 2 {
                    line_times[arm].push(ms);
                }
                let t = Instant::now();
                let got = if arm == 0 {
                    sse::consume(&mut old(Cursor::new(&bytes), cap), || Ok(0.0))
                } else {
                    sse::consume(&mut new(Cursor::new(&bytes), cap), || Ok(0.0))
                }
                .unwrap();
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                assert_eq!(got, expected);
                if i >= 2 {
                    full_times[arm].push(ms);
                }
            }
        }
        let [line_before, line_after] = line_times;
        let [full_before, full_after] = full_times;
        cases.push(
            json!({"events":n,"delta_bytes":size,"input_bytes":bytes.len(),
            "line_before":stats(line_before),"line_after":stats(line_after),
            "full_before":stats(full_before),"full_after":stats(full_after)}),
        );
    }
    println!(
        "TRANSPORT_BORROWED_LINES={}",
        json!({"pairs":11,"warmups":2,"cases":cases})
    );
}

impl<R: Read> LineSource for LegacyStream<R> {
    fn line(&mut self) -> Result<Option<&[u8]>> {
        self.line.clear();
        let n = self
            .reader
            .by_ref()
            .take((MAX_SSE_LINE_BYTES + 1) as u64)
            .read_until(b'\n', &mut self.line)
            .map_err(|_| {
                if expired(self.deadline) {
                    LIMIT
                } else {
                    NETWORK
                }
            })?;
        require(n <= MAX_SSE_LINE_BYTES, "responses_sse_frame_limit")?;
        require(!expired(self.deadline), LIMIT)?;
        Ok((n != 0).then_some(self.line.as_slice()))
    }
}

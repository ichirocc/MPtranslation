//! Only the last part of the speed check: `whole_times PLAMO_GGUF [THREADS]`.
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let threads = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(4);
    let mut report = String::new();
    magi_core::bench::whole(&a[1], threads, &mut |s, _| println!("{s}"), &mut report);
}

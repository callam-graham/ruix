fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    println!("args={}", args.join(","));
    println!("GREETING={}", std::env::var("GREETING").unwrap_or_default());
    match args.first().map(std::fs::read_to_string) {
        Some(Ok(text)) => println!("read: {}", text.trim()),
        Some(Err(e)) => println!("error: {e}"),
        None => {}
    }
    std::process::exit(3);
}

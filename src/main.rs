fn main() {
    match cmdloom::cli::run() {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("cmdloom: {e}");
            std::process::exit(1)
        }
    }
}

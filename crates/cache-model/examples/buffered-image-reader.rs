//! Windows ordinary-file experiment. No real device or VM is opened.
#[cfg(windows)]
#[allow(dead_code)]
#[path = "../../../experiments/file-block-cache/cache.rs"]
mod cache;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use std::io;
    // At most seven arguments are valid. Keep one extra to reject trailing input.
    let args: Vec<_> = std::env::args_os().skip(1).take(8).collect();
    let result = std::env::current_dir().and_then(|dir| {
        cache::read_stream::run(&args, &dir, io::stdin().lock(), io::stdout().lock())
    });
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("buffered-image-reader: {error}");
            std::process::ExitCode::from(if error.kind() == io::ErrorKind::InvalidInput {
                2
            } else {
                1
            })
        }
    }
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("buffered-image-reader requires Windows");
    std::process::ExitCode::from(2)
}

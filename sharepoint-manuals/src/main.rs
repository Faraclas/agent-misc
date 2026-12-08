fn main() {
    // Rust ignores SIGPIPE, so printing to a closed pipe (`sharepoint-manuals ... | head`) would panic. Restore the
    // default: the program ends quietly when the reader is gone, like other command-line tools.
    #[cfg(unix)]
    // SAFETY: called before any other thread starts; SIG_DFL is a valid handler for SIGPIPE.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    std::process::exit(sharepoint_manuals::cli::main());
}

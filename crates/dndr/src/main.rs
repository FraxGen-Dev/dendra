use std::process::ExitCode;

fn main() -> ExitCode {
    let argv: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if argv
        .first()
        .is_some_and(|a| a == dendra_daemon::PICK_FOLDER_ARG)
    {
        return ExitCode::from(dendra_daemon::pick_folder_child(&argv[1..]));
    }
    ExitCode::from(dndr::cli::main(argv, &mut dndr::cli::output::Std))
}

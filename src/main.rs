#![cfg_attr(not(test), windows_subsystem = "windows")]

use svg2gcode_app::{cli, gui, VERSION};

#[cfg(target_os = "windows")]
fn attach_parent_console_if_needed() {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::System::Console::{
        AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE,
    };
    unsafe {
        let h_out = GetStdHandle(STD_OUTPUT_HANDLE);
        if h_out.is_null() || h_out == INVALID_HANDLE_VALUE {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn attach_parent_console_if_needed() {}

fn main() {
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    if !raw_args.is_empty() {
        attach_parent_console_if_needed();
    }

    let args = match cli::parse_args(&raw_args) {
        Ok(a) => a,
        Err(err) => {
            attach_parent_console_if_needed();
            eprintln!("Ошибка аргументов: {err}");
            eprintln!("Запустите с --help для справки.");
            std::process::exit(2);
        }
    };

    if args.show_help {
        attach_parent_console_if_needed();
        println!("{}", cli::help_text());
        return;
    }
    if args.show_version {
        attach_parent_console_if_needed();
        println!("SVG2GCode {VERSION}");
        return;
    }

    if args.cli || (args.out.is_some() && !args.gui) {
        attach_parent_console_if_needed();
        let code = cli::run_cli(&args);
        std::process::exit(code);
    }

    let init_cfg = cli::args_to_cfg(&args).ok();
    let init_y_flip = if args.y_flip { Some(true) } else { None };
    let init_also = if args.also_yflip { Some(true) } else { None };
    if let Err(err) = gui::run_gui(
        args.input,
        init_cfg,
        init_y_flip,
        init_also,
        args.lang,
    ) {
        attach_parent_console_if_needed();
        eprintln!("Ошибка запуска GUI: {err}");
        std::process::exit(1);
    }
}

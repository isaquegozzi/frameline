#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

/// Optional Linux/Wayland WebKitGTK software-compositor fallback (100% safe Rust, zero `unsafe`).
///
/// Modern WebKitGTK (>= 2.48) + NVIDIA drivers (>= 555 with Wayland explicit sync) render smoothly
/// at 60-180fps using hardware GPU DMABUF compositing. Forcing `WEBKIT_DISABLE_DMABUF_RENDERER=1`
/// drops WebKitGTK onto single-threaded CPU Cairo software compositing (~20fps), so we keep GPU
/// acceleration enabled by default and only re-exec with `WEBKIT_DISABLE_DMABUF_RENDERER=1` when
/// explicitly requested via `FRAMELINE_DISABLE_DMABUF=1`.
#[cfg(target_os = "linux")]
fn apply_linux_nvidia_webkit_guard() {
    use std::env;
    use std::os::unix::process::CommandExt;
    use std::process::Command;

    let force_disable = env::var_os("FRAMELINE_DISABLE_DMABUF").is_some();
    let dmabuf_unset = env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none();

    if force_disable
        && dmabuf_unset
        && let Ok(exe) = env::current_exe()
    {
        let args: Vec<_> = env::args_os().skip(1).collect();
        let err = Command::new(exe)
            .args(args)
            .env("WEBKIT_DISABLE_DMABUF_RENDERER", "1")
            .exec();
        eprintln!(
            "frameline-desktop: note: could not apply WEBKIT_DISABLE_DMABUF_RENDERER=1 via exec ({err}); continuing"
        );
    }
}

#[cfg(not(target_os = "linux"))]
fn apply_linux_nvidia_webkit_guard() {}

fn main() -> ExitCode {
    apply_linux_nvidia_webkit_guard();

    match frameline_desktop_lib::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("Frameline desktop fatal error: {err:#}");
            ExitCode::FAILURE
        }
    }
}

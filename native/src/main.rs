#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod forms;
mod i18n;
mod icons;
mod pages;
mod providers;
mod solar_data;
mod ui;
#[cfg(test)]
mod ui_tests;

use anyhow::{Context, Result, bail};
use freedrive::{
    config::{Config, Paths},
    service::Service,
};
use std::{fs, path::PathBuf};

fn main() {
    if let Err(error) = run() {
        let message = format!("{error:#}");
        eprintln!("FreeDrive: {message}");
        #[cfg(windows)]
        {
            let message: Vec<u16> = message.encode_utf16().chain(Some(0)).collect();
            let title: Vec<u16> = "FreeDrive".encode_utf16().chain(Some(0)).collect();
            // SAFETY: both strings are terminated and valid until MessageBox returns.
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
                    std::ptr::null_mut(),
                    message.as_ptr(),
                    title.as_ptr(),
                    0x10,
                );
            }
        }
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let mut data = None;
    let mut components = None;
    let mut snapshot = None;
    let mut background = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--data-dir" => data = Some(PathBuf::from(args.next().context("--data-dir 需要目录")?)),
            "--components-dir" => {
                components = Some(PathBuf::from(
                    args.next().context("--components-dir 需要目录")?,
                ))
            }
            "--snapshot" => {
                snapshot = Some(PathBuf::from(
                    args.next().context("--snapshot 需要输出目录")?,
                ))
            }
            "--service" => background = true,
            "--version" => {
                println!("FreeDrive {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            "--help" => {
                println!(
                    "FreeDrive [--data-dir <path>] [--components-dir <path>] [--service]\nFreeDrive --snapshot <output-directory>"
                );
                return Ok(());
            }
            _ => bail!("未知参数：{arg}"),
        }
    }
    icons::install();
    if let Some(destination) = snapshot {
        return snapshots(destination);
    }
    freedrive::platform::initialize()?;
    let paths = Paths::resolve(data)?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(paths.data.join("instance.lock"))?;
    if fs2::FileExt::try_lock_exclusive(&lock).is_err() {
        fs::write(paths.data.join("focus.request"), b"show")?;
        return Ok(());
    }
    let service = Service::new(paths.clone(), freedrive::process::binaries(components)?)?;
    background |= service.config.settings.start_hide;
    let config = service.config.clone();
    let initial_options = ui::options(&config.settings.window);
    let app = ui::DriveApp::new(Some(service), paths, config);
    if background {
        cpui::run_in_background(initial_options, app)?;
    } else {
        cpui::run(initial_options, app)?;
    }
    drop(lock);
    Ok(())
}

fn snapshots(destination: PathBuf) -> Result<()> {
    fs::create_dir_all(&destination)?;
    let data = tempfile::tempdir()?;
    let paths = Paths::at(data.path().to_path_buf())?;
    let mut app = ui::DriveApp::new(None, paths, Config::default());
    for dark in [false, true] {
        for (page, name) in [
            (ui::Page::Storage, "storage"),
            (ui::Page::Files, "files"),
            (ui::Page::Mounts, "mounts"),
            (ui::Page::Transfers, "transfers"),
            (ui::Page::Tasks, "tasks"),
            (ui::Page::Settings, "settings"),
            (ui::Page::About, "about"),
        ] {
            app.page = page;
            app.settings.theme_mode = if dark { "dark" } else { "light" }.into();
            let mut renderer = cpui::Offscreen::new(1120.0, 760.0, 1.0)?;
            let mut context = cpui::Context::new(if dark {
                cpui::Theme::dark()
            } else {
                cpui::Theme::light()
            });
            context.frame(&mut renderer, &mut app);
            context.frame(&mut renderer, &mut app);
            let image = renderer.snapshot();
            let mut rgba = Vec::with_capacity(image.pixels.len() * 4);
            for &p in &image.pixels {
                rgba.extend([(p >> 16) as u8, (p >> 8) as u8, p as u8, 255]);
            }
            let path = destination.join(format!(
                "{name}-{}.png",
                if dark { "dark" } else { "light" }
            ));
            fs::write(
                &path,
                cpui_render::png::encode(image.width, image.height, &rgba),
            )?;
            println!("{}", path.display());
        }
    }
    Ok(())
}

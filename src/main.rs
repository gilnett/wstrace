// wstrace - Main Application Entry Point

#![deny(unused)]
#![deny(unsafe_op_in_unsafe_fn)]

use std::process;
use std::sync::mpsc::sync_channel;

use clap::Parser;

use wstrace::capture::{spawn_target_process, EtwConsumer, NetworkProbe, Win32Probe};
use wstrace::cli::{parse_category_filter, Cli, Commands, OutputMode};
use wstrace::event::TraceEvent;
use wstrace::output;
use wstrace::tui::{self, app::App};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Cli::parse();
    let category_filter = parse_category_filter(&args.category)?;

    // Resolve target PID and process name
    let (target_pid, target_name) = match &args.command {
        Commands::Run {
            command,
            args: cmd_args,
        } => {
            if args.mode == OutputMode::Stream {
                println!("[INFO] Launching target binary: '{}'", command);
            }
            let suppress_output = args.mode == OutputMode::Tui;
            let launched = spawn_target_process(command, cmd_args, suppress_output)
                .map_err(|e| format!("Failed to spawn process '{}': {}", command, e))?;
            (launched.pid, command.clone())
        }
        Commands::Attach { pid, name } => {
            if let Some(p) = pid {
                (*p, format!("PID:{}", p))
            } else if let Some(n) = name {
                let found_pid = find_pid_by_name(n)?;
                (found_pid, n.clone())
            } else {
                eprintln!("[ERROR] Specify either --pid or --name for the attach command.");
                process::exit(1);
            }
        }
        Commands::All => (0, "SYSTEM-WIDE".to_string()),
    };

    let elevation = wstrace::capture::detect_elevation();
    if args.mode == OutputMode::Stream {
        println!("[INFO] Privilege level: {}", elevation.as_str());
        if target_pid == 0 {
            if !elevation.is_elevated() {
                println!("[WARN] System-wide trace running without Administrator elevation; restricted to current user session.");
            }
            println!("[INFO] Monitoring all system processes (System-wide trace)");
        } else {
            println!("[INFO] Monitoring '{}' (PID: {})", target_name, target_pid);
        }
    }

    // Bounded event bus prevents high-rate traced processes from exhausting host RAM
    let channel_cap = args.buffer_size.clamp(1024, 100_000);
    let (event_tx, event_rx) = sync_channel::<TraceEvent>(channel_cap);

    // Initialize Win32 and ETW monitoring probes (track children by default for 'run')
    let track_children = args.track_children || matches!(args.command, Commands::Run { .. });
    let probe = Win32Probe::new(target_pid, target_name.clone(), track_children);
    probe.start_monitor(event_tx.clone());

    let network_probe = NetworkProbe::new(target_pid, target_name.clone());
    network_probe.start(event_tx.clone());

    let etw = EtwConsumer::new(target_pid);
    etw.start(event_tx.clone());

    let collected_events = match args.mode {
        OutputMode::Tui => {
            let app = App::new(
                target_pid,
                target_name.clone(),
                args.only_failures,
                args.include_pattern.clone(),
                args.exclude_pattern.clone(),
                args.buffer_size,
            )
            .with_category(category_filter);
            tui::run_tui_with_options(app, event_rx, args.duration, args.output.as_deref())
                .unwrap_or_else(|e| {
                    eprintln!("[ERROR] TUI error: {:?}", e);
                    Vec::new()
                })
        }
        OutputMode::Stream => output::run_stream(event_rx, &args, target_pid),
    };

    // Stop probes
    probe.stop();
    network_probe.stop();
    etw.stop();

    // Summary counters display
    output::print_summary(&target_name, target_pid, &collected_events);

    // Export JSON if requested
    if let Some(json_path) = &args.export_json {
        if let Err(e) = output::export_json(json_path, &collected_events) {
            eprintln!(
                "[ERROR] Failed to export JSON trace to '{}': {:?}",
                json_path, e
            );
        }
    }

    // Export to Windows clipboard if requested
    if args.to_clipboard && !collected_events.is_empty() {
        let mut buffer = String::with_capacity(collected_events.len() * 128);
        for ev in &collected_events {
            buffer.push_str(&format!(
                "[{}] [{}] {} -> {} ({}) | Details: {}\r\n",
                ev.timestamp,
                ev.category.as_str(),
                ev.operation,
                ev.result,
                ev.target,
                ev.details
            ));
        }
        if tui::clipboard::set_clipboard_text(&buffer) {
            println!(
                "[OK] All {} events copied to Windows clipboard.",
                collected_events.len()
            );
        }
    }

    Ok(())
}

fn find_pid_by_name(name: &str) -> Result<u32, String> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    let mut matches = Vec::new();
    let target_lower = name.to_lowercase();

    unsafe {
        let h_snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if h_snap == INVALID_HANDLE_VALUE {
            return Err("Failed to create process snapshot.".to_string());
        }

        let mut pe: PROCESSENTRY32W = std::mem::zeroed();
        pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;

        if Process32FirstW(h_snap, &mut pe) != 0 {
            loop {
                let proc_name = String::from_utf16_lossy(
                    &pe.szExeFile[..pe
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(pe.szExeFile.len())],
                );
                if proc_name.to_lowercase() == target_lower {
                    matches.push(pe.th32ProcessID);
                }

                if Process32NextW(h_snap, &mut pe) == 0 {
                    break;
                }
            }
        }
        CloseHandle(h_snap);
    }

    match matches.as_slice() {
        [] => Err(format!("No active process named '{}' found.", name)),
        [single] => Ok(*single),
        many => {
            let pid_list: Vec<String> = many.iter().map(|p| p.to_string()).collect();
            Err(format!(
                "Ambiguous process name '{}': multiple PIDs matched ({}). Re-run with --pid <PID>.",
                name,
                pid_list.join(", ")
            ))
        }
    }
}

use argo_core::{
    ArgoConfig, ArgoEngine, ArgoEvent, ConflictPolicy, IncomingPolicy, DEFAULT_TRANSFER_PORT,
};
use clap::{Parser, Subcommand, ValueEnum};
use std::io::{self, Write};
use std::path::PathBuf;
use std::time::Duration;

#[derive(Parser)]
#[command(name = "argo-cli", about = "Argo LAN file & folder transfer CLI")]
struct Cli {
    /// Custom data directory (identity + SQLite DB)
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,

    /// HTTPS/mTLS listen port
    #[arg(long, global = true, default_value_t = DEFAULT_TRANSFER_PORT)]
    port: u16,

    /// Override local device display name
    #[arg(long, global = true)]
    name: Option<String>,

    /// Default downloads directory
    #[arg(long, global = true)]
    download_dir: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Clone, Copy, ValueEnum)]
enum PolicyArg {
    Ask,
    Auto,
    Block,
}

impl From<PolicyArg> for IncomingPolicy {
    fn from(value: PolicyArg) -> Self {
        match value {
            PolicyArg::Ask => IncomingPolicy::Ask,
            PolicyArg::Auto => IncomingPolicy::AutoAccept,
            PolicyArg::Block => IncomingPolicy::Block,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum ConflictArg {
    AutoRename,
    Overwrite,
    Skip,
}

impl From<ConflictArg> for ConflictPolicy {
    fn from(value: ConflictArg) -> Self {
        match value {
            ConflictArg::AutoRename => ConflictPolicy::AutoRename,
            ConflictArg::Overwrite => ConflictPolicy::Overwrite,
            ConflictArg::Skip => ConflictPolicy::Skip,
        }
    }
}

#[derive(Subcommand)]
enum Commands {
    /// Show local device ID, name, and certificate fingerprint
    Info,
    /// Run background listener daemon for discovery, pairing, and incoming transfers
    Daemon {
        /// Automatically accept incoming transfers from paired peers
        #[arg(long)]
        auto_accept: bool,
    },
    /// Discover peers on LAN and print them
    Peers {
        /// Seconds to listen for announcements
        #[arg(long, default_value_t = 3)]
        wait: u64,
    },
    /// Pair with a remote peer at host:port
    Pair {
        /// Target address (e.g. 192.168.1.42:53318)
        addr: String,
        /// Optional 6-digit PIN (otherwise prompted interactively)
        #[arg(long)]
        pin: Option<String>,
    },
    /// Unpair (revoke) a paired peer by device ID
    Unpair {
        device_id: String,
    },
    /// Configure incoming policy for a paired peer
    Policy {
        device_id: String,
        policy: PolicyArg,
        #[arg(long)]
        dest: Option<PathBuf>,
        #[arg(long, value_enum, default_value_t = ConflictArg::AutoRename)]
        conflict: ConflictArg,
    },
    /// Send files and/or folders to a paired peer (device ID or host:port)
    Send {
        target: String,
        #[arg(required = true)]
        paths: Vec<PathBuf>,
    },
    /// Show recent transfer history
    History {
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "argo_core=info,warn".into()),
        )
        .init();

    let cli = Cli::parse();
    let mut cfg = ArgoConfig::with_defaults();
    if let Some(d) = cli.data_dir {
        cfg.data_dir = d;
    }
    if let Some(dl) = cli.download_dir {
        cfg.default_download_dir = dl;
    }
    cfg.device_name = cli.name;
    cfg.listen_port = cli.port;

    match cli.command {
        Commands::Info => {
            cfg.enable_discovery = false;
            cfg.listen_port = 0;
            let engine = ArgoEngine::start(cfg).await?;
            let info = engine.local_info()?;
            println!("Device Name : {}", info.name);
            println!("Device ID   : {} ({})", info.display_id, info.device_id);
            println!("OS          : {}", info.os.as_str());
            println!("Cert FP     : {}", info.cert_fp);
            engine.shutdown();
        }
        Commands::Daemon { auto_accept } => {
            let engine = ArgoEngine::start(cfg).await?;
            let info = engine.local_info()?;
            println!(
                "Argo daemon listening on port {} | ID: {} | Name: {}",
                info.port, info.display_id, info.name
            );
            let mut events = engine.subscribe_events();
            let engine_c = engine.clone();
            tokio::spawn(async move {
                while let Ok(ev) = events.recv().await {
                    match ev {
                        ArgoEvent::PeerUpdated { peer } => {
                            println!(
                                "[PEER] {} ({}) @ {}:{} paired={}",
                                peer.name,
                                peer.display_id,
                                peer.ip.as_deref().unwrap_or("?"),
                                peer.port.unwrap_or(0),
                                peer.paired
                            );
                        }
                        ArgoEvent::PairingPinRequired {
                            peer_name,
                            peer_id,
                            pin,
                            ..
                        } => {
                            println!("\n==========================================");
                            println!("  PAIRING REQUEST from {peer_name} ({peer_id})");
                            println!("  PIN: {pin}");
                            println!("==========================================\n");
                        }
                        ArgoEvent::PeerPaired { peer } => {
                            println!("[PAIRED] {} ({})", peer.name, peer.display_id);
                        }
                        ArgoEvent::IncomingTransferRequest {
                            transfer_id,
                            peer_name,
                            root_name,
                            total_bytes,
                            file_count,
                            destination_dir,
                            ..
                        } => {
                            if auto_accept {
                                println!(
                                    "[TRANSFER] Auto-accepting '{root_name}' ({file_count} files, {total_bytes} B) from {peer_name} -> {destination_dir}"
                                );
                                let _ = engine_c
                                    .respond_incoming_transfer(&transfer_id, true, None)
                                    .await;
                            } else {
                                println!(
                                    "\n[TRANSFER] {peer_name} wants to send '{root_name}' ({file_count} files, {total_bytes} B) -> {destination_dir}"
                                );
                                print!("Accept? [y/N]: ");
                                let _ = io::stdout().flush();
                                let mut ans = String::new();
                                let accept = tokio::task::spawn_blocking(move || {
                                    let _ = io::stdin().read_line(&mut ans);
                                    ans.trim().eq_ignore_ascii_case("y")
                                })
                                .await
                                .unwrap_or(false);
                                let _ = engine_c
                                    .respond_incoming_transfer(&transfer_id, accept, None)
                                    .await;
                            }
                        }
                        ArgoEvent::TransferCompleted {
                            root_name,
                            destination_dir,
                            ..
                        } => {
                            println!(
                                "[COMPLETED] '{root_name}' saved to {}",
                                destination_dir.as_deref().unwrap_or("-")
                            );
                        }
                        ArgoEvent::TransferFailed {
                            root_name, error, ..
                        } => {
                            println!("[FAILED] '{root_name}': {error}");
                        }
                        ArgoEvent::ClipboardReceived { item } => {
                            println!(
                                "[CLIPBOARD] Received {} chars from {}",
                                item.text.chars().count(),
                                item.peer_name
                            );
                        }
                        _ => {}
                    }
                }
            });

            tokio::signal::ctrl_c().await?;
            println!("Shutting down...");
            engine.shutdown();
        }
        Commands::Peers { wait } => {
            cfg.listen_port = 0;
            let engine = ArgoEngine::start(cfg).await?;
            tokio::time::sleep(Duration::from_secs(wait)).await;
            let peers = engine.list_peers();
            if peers.is_empty() {
                println!("No peers discovered.");
            } else {
                for p in peers {
                    println!(
                        "{} | {} | {} | online={} | paired={} | {}:{}",
                        p.device_id,
                        p.name,
                        p.os.as_str(),
                        p.online,
                        p.paired,
                        p.ip.as_deref().unwrap_or("-"),
                        p.port.unwrap_or(0)
                    );
                }
            }
            engine.shutdown();
        }
        Commands::Pair { addr, pin } => {
            cfg.listen_port = 0;
            let (host, port) = parse_host_port(&addr);
            let engine = ArgoEngine::start(cfg).await?;
            let start = engine.start_pairing(&host, port).await?;
            println!(
                "Pairing with {} ({})...",
                start.peer_name, start.peer_id
            );
            let pin_val = match pin {
                Some(p) => p,
                None => {
                    print!("Enter 6-digit PIN shown on {}: ", start.peer_name);
                    io::stdout().flush()?;
                    let mut s = String::new();
                    io::stdin().read_line(&mut s)?;
                    s.trim().to_string()
                }
            };
            let peer = engine.submit_pairing_pin(&start.session_id, &pin_val).await?;
            println!("Paired with {} ({})", peer.name, peer.display_id);
            engine.shutdown();
        }
        Commands::Unpair { device_id } => {
            cfg.enable_discovery = false;
            cfg.listen_port = 0;
            let engine = ArgoEngine::start(cfg).await?;
            engine.unpair_peer(&device_id)?;
            println!("Unpaired {device_id}");
            engine.shutdown();
        }
        Commands::Policy {
            device_id,
            policy,
            dest,
            conflict,
        } => {
            cfg.enable_discovery = false;
            cfg.listen_port = 0;
            let engine = ArgoEngine::start(cfg).await?;
            let view = engine.set_peer_policy(
                &device_id,
                policy.into(),
                dest.map(|p| p.to_string_lossy().to_string()),
                conflict.into(),
            )?;
            println!(
                "Updated {}: policy={:?}, conflict={:?}, dest={:?}",
                view.name, view.incoming_policy, view.conflict_policy, view.destination_dir
            );
            engine.shutdown();
        }
        Commands::Send { target, paths } => {
            cfg.listen_port = 0;
            let engine = ArgoEngine::start(cfg).await?;
            let mut events = engine.subscribe_events();
            tokio::spawn(async move {
                while let Ok(ev) = events.recv().await {
                    if let ArgoEvent::TransferProgress {
                        bytes_transferred,
                        total_bytes,
                        files_completed,
                        file_count,
                        speed_bytes_per_sec,
                        ..
                    } = ev
                    {
                        let pct = if total_bytes > 0 {
                            (bytes_transferred as f64 / total_bytes as f64) * 100.0
                        } else {
                            100.0
                        };
                        let mbps = speed_bytes_per_sec as f64 / (1024.0 * 1024.0);
                        eprint!(
                            "\rProgress: {pct:.1}% ({files_completed}/{file_count} files, {mbps:.2} MB/s)   "
                        );
                    }
                }
            });

            let tid = if target.contains(':') || target.contains('.') {
                let (host, port) = parse_host_port(&target);
                engine.send_paths_to_addr(&host, port, paths).await?
            } else {
                tokio::time::sleep(Duration::from_secs(2)).await;
                engine.send_paths(&target, paths).await?
            };
            eprintln!();
            println!("Transfer completed: {tid}");
            engine.shutdown();
        }
        Commands::History { limit } => {
            cfg.enable_discovery = false;
            cfg.listen_port = 0;
            let engine = ArgoEngine::start(cfg).await?;
            for rec in engine.list_transfers(limit)? {
                println!(
                    "{} | {:?} | {} | {} | {}/{} B | {:?}",
                    rec.transfer_id,
                    rec.direction,
                    rec.peer_name,
                    rec.root_name,
                    rec.transferred_bytes,
                    rec.total_bytes,
                    rec.status
                );
            }
            engine.shutdown();
        }
    }

    Ok(())
}

fn parse_host_port(addr: &str) -> (String, u16) {
    if let Some((h, p)) = addr.rsplit_once(':') {
        if let Ok(port) = p.parse::<u16>() {
            return (h.trim_matches(|c| c == '[' || c == ']').to_string(), port);
        }
    }
    (addr.to_string(), DEFAULT_TRANSFER_PORT)
}

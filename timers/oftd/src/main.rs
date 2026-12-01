use clap::Parser;
use oft_sim::fake_node::FakeNode;
use oft_sim::{NodeClock, Pass, Repeat, Scene};
use oftd::link::FakeLink;
use oftd::protocol::Config;
use oftd::{serve, Timer, TimerConfig};
use std::net::SocketAddr;

/// oftd — OFT Timer for Linux.
#[derive(Parser, Debug)]
#[command(version, about)]
struct Args {
    /// Address to serve the OFT Protocol on.
    #[arg(long, default_value = "0.0.0.0:7270")]
    listen: SocketAddr,
    /// Run against a simulated Node instead of hardware.
    #[arg(long)]
    fake: bool,
    /// Fake Node: seconds between synthetic passes for the pilot on seat 0 (0 = none).
    #[arg(long, default_value_t = 8.0)]
    fake_lap_s: f64,
    /// Fake Node: every seat has its own pilot; each is this many percent slower than the
    /// seat before it.
    #[arg(long, default_value_t = 4.0)]
    fake_lap_spread: f64,
    /// Fake Node: each lap is up to this many seconds shorter or longer than the pilot's usual.
    #[arg(long, default_value_t = 0.3)]
    fake_lap_jitter_s: f64,
    /// Fake Node: pass height above the floor, dB.
    #[arg(long, default_value_t = 36.0)]
    fake_height_db: f64,
    /// Serial port of a real Node, e.g. /dev/ttyACM0 (XIAO C5 over USB-C) or a USB-UART adapter.
    #[arg(long)]
    serial: Option<String>,
    /// Baud rate for --serial.
    #[arg(long, default_value_t = 921_600)]
    baud: u32,
    /// File the saved settings are kept in. Default: ~/.config/oftd/settings.json with a
    /// real Node, none with --fake.
    #[arg(long)]
    settings: Option<std::path::PathBuf>,
    /// Keep nothing across a restart, even with a real Node.
    #[arg(long, conflicts_with = "settings")]
    no_settings: bool,
    /// The Node is an STM32 on the serial port with its reset line on this GPIO (BCM number)
    /// and BOOT0 on --stm32-boot0-gpio, as on RotorHazard-style boards (17 and 27). With
    /// both, the Timer page can update the Node's firmware.
    #[arg(long, requires = "stm32_boot0_gpio", requires = "serial")]
    stm32_reset_gpio: Option<u8>,
    /// See --stm32-reset-gpio.
    #[arg(long, requires = "stm32_reset_gpio")]
    stm32_boot0_gpio: Option<u8>,
    /// The Node is an ESP32-C5 on the serial port (its D6/D7 pins) with its EN pin on this
    /// GPIO (BCM number) and BOOT on --esp-boot-gpio. With both, the Timer page can update
    /// the Node's firmware.
    #[arg(long, requires = "esp_boot_gpio", requires = "serial", conflicts_with = "stm32_reset_gpio")]
    esp_en_gpio: Option<u8>,
    /// See --esp-en-gpio.
    #[arg(long, requires = "esp_en_gpio")]
    esp_boot_gpio: Option<u8>,
    /// Timer id advertised to clients.
    #[arg(long)]
    id: Option<String>,
    /// Do not advertise the Timer over mDNS (`_oft._tcp`).
    #[arg(long)]
    no_mdns: bool,
    /// Print the Timer id these options give and stop. The service installer names the
    /// machine with it.
    #[arg(long)]
    print_id: bool,
}

#[tokio::main]
async fn main() {
    let args = Args::parse();
    if args.print_id {
        println!("{}", args.id.clone().unwrap_or_else(|| TimerConfig::default().id));
        return;
    }
    let link: Box<dyn oftd::link::NodeLink> = if args.fake {
        // Fake Node booted 1.5 s before us and runs 30 ppm fast.
        let mut node = FakeNode::new(Scene::default(), NodeClock { offset_us: -1_500_000, ppm: 30.0 }, 42);
        if args.fake_lap_s > 0.0 {
            // One pilot per seat: seat 0 laps every `fake_lap_s`, each further seat a little
            // slower, and they come through the gate 0.4 s apart at the start.
            for seat in 0..8u8 {
                let period = args.fake_lap_s * (1.0 + args.fake_lap_spread.max(0.0) / 100.0 * seat as f64);
                let mut scene = Scene::default();
                scene.repeat = Some(Repeat {
                    first_us: 2_000_000 + seat as u64 * 400_000,
                    period_us: (period * 1e6) as u64,
                    pass: Pass { center_us: 0, height_db: args.fake_height_db, width_us: 130_000.0, dip: 0.4 },
                    jitter_us: (args.fake_lap_jitter_s.max(0.0) * 1e6) as u64,
                    seed: 1000 + seat as u64,
                });
                node.set_seat_scene(seat, scene);
            }
        }
        Box::new(FakeLink(node))
    } else if let Some(port) = args.serial {
        match oftd::serial::SerialLink::open(&port, args.baud) {
            Ok(l) => Box::new(l),
            Err(e) => {
                eprintln!("oftd: cannot open {port}: {e}");
                std::process::exit(2);
            }
        }
    } else {
        eprintln!("oftd: choose --fake or --serial <port>");
        std::process::exit(2);
    };

    let mut cfg = TimerConfig::default();
    if let Some(id) = args.id {
        cfg.id = id;
    }
    if let (Some(reset), Some(boot0)) = (args.stm32_reset_gpio, args.stm32_boot0_gpio) {
        cfg.node_fw = Some(oftd::nodefw::NodeFlasher::Stm32(oftd::nodefw::Stm32Pins { reset, boot0 }));
        eprintln!("oftd: can update an STM32 Node (reset on GPIO{reset}, BOOT0 on GPIO{boot0})");
    }
    if let (Some(en), Some(boot)) = (args.esp_en_gpio, args.esp_boot_gpio) {
        cfg.node_fw = Some(oftd::nodefw::NodeFlasher::Esp(oftd::nodefw::EspPins { en, boot }));
        eprintln!("oftd: can update an ESP32-C5 Node (EN on GPIO{en}, BOOT on GPIO{boot})");
    }
    cfg.settings = match (args.settings, args.no_settings || args.fake) {
        (Some(path), _) => Some(path),
        (None, true) => None,
        (None, false) => oftd::settings::default_path(),
    };
    match &cfg.settings {
        Some(path) => eprintln!("oftd: settings in {}", path.display()),
        None => eprintln!("oftd: settings are not kept across a restart"),
    }
    let timer = Timer::new(cfg, link, Config::default());
    let driver = tokio::spawn(timer.clone().run());
    match serve(timer.clone(), args.listen).await {
        Ok((addr, server)) => {
            eprintln!("oftd {} serving http://{addr}/oft/v1  (ws: /oft/v1/stream)", timer.cfg.id);
            let mdns = if args.no_mdns {
                None
            } else {
                match oftd::mdns::advertise(timer.clone(), addr) {
                    Ok(a) => {
                        eprintln!("oftd: advertising {} over mDNS", a.fullname());
                        Some(a)
                    }
                    Err(e) => {
                        eprintln!("oftd: mDNS advertising unavailable: {e}");
                        None
                    }
                }
            };
            tokio::select! {
                _ = async { tokio::join!(server, driver) } => {}
                _ = shutdown_signal() => {}
            }
            if let Some(a) = mdns {
                a.shutdown();
            }
        }
        Err(e) => {
            eprintln!("oftd: cannot bind {}: {e}", args.listen);
            std::process::exit(1);
        }
    }
}

/// Resolves on Ctrl-C or SIGTERM, so the mDNS goodbye is sent before exit.
async fn shutdown_signal() {
    use tokio::signal::unix::{signal, SignalKind};
    let mut term = signal(SignalKind::terminate()).expect("SIGTERM handler");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
    }
}

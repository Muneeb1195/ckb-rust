//! ckb-rust - command line client for the ckb-rust daemon.
//!
//! Talks to `org.ckb.Rust.Daemon` over D-Bus; no device access from this process.

use ckb_devices::protocol::bragi::poll_hz;
use zbus::proxy;

#[proxy(
    interface = "org.ckb.Rust.Daemon1",
    default_service = "org.ckb.Rust.Daemon",
    default_path = "/org/ckb/Rust/Daemon"
)]
trait Daemon {
    async fn list_devices(&self) -> zbus::Result<Vec<(String, String, String, String)>>;
    async fn device_count(&self) -> zbus::Result<u32>;
    async fn active_device(&self) -> zbus::Result<String>;
    async fn set_active_device(&self, id: &str) -> zbus::Result<String>;
    async fn set_effect(&self, spec: &str) -> zbus::Result<String>;
    async fn current_effect(&self) -> zbus::Result<String>;
    async fn set_brightness(&self, level: u8) -> zbus::Result<()>;
    async fn current_brightness(&self) -> zbus::Result<u8>;
    async fn set_brightness_percent(&self, pct: u8) -> zbus::Result<()>;
    async fn current_brightness_percent(&self) -> zbus::Result<u8>;
    async fn device_details(&self) -> zbus::Result<(u32, u32, u8)>;
    async fn set_poll_rate(&self, hz: u32) -> zbus::Result<()>;
    async fn battery_status(&self) -> zbus::Result<(u8, u8)>;
    async fn get_win_lock(&self) -> zbus::Result<bool>;
    async fn set_win_lock(&self, locked: bool) -> zbus::Result<()>;
    async fn get_dpi(&self) -> zbus::Result<(u8, u16, u16)>;
    async fn set_dpi(&self, stage: u8, x: u16, y: u16) -> zbus::Result<()>;
    async fn get_angle_snap(&self) -> zbus::Result<bool>;
    async fn set_angle_snap(&self, enabled: bool) -> zbus::Result<()>;
    async fn get_keymap(&self) -> zbus::Result<String>;
    async fn get_bindings(&self) -> zbus::Result<String>;
    async fn set_binding(&self, key_id: &str, action_json: &str) -> zbus::Result<()>;
    async fn clear_binding(&self, key_id: &str) -> zbus::Result<()>;
    async fn set_wheel_mode(&self, mode: &str) -> zbus::Result<()>;
    async fn list_profiles(&self) -> zbus::Result<Vec<(String, String, u8)>>;
    async fn save_profile(&self, name: &str, spec: &str, brightness: u8) -> zbus::Result<String>;
    async fn delete_profile(&self, name: &str) -> zbus::Result<()>;
    async fn apply_profile(&self, name: &str) -> zbus::Result<String>;
    async fn import_ckb_profile(&self, name: &str, contents: &str) -> zbus::Result<String>;
}

fn usage() {
    println!(
        "usage: ckb-rust <command>

commands:
  list                         list attached supported devices (default)
  count                        number of attached devices
  use <vid:pid>                select active device when multiple are attached
  effect [spec]                set an effect or print the current one
                               effects: off, rainbow[:speed], static:#rrggbb,
                               breathing:#rrggbb[:speed], wave:#rrggbb[:speed],
                               gradient:#a-#b, pulse:#rrggbb[:speed],
                               comet:#rrggbb[:speed], visor:#a-#b[:speed],
                               raindrops:#rrggbb[:speed],
                               reactive:#base-#flash[:speed],
                               ripple:#base-#flash[:speed], audio[:#low-#high],
                               perkey:w=#ff0000;a=#00ff00, screen, thermal, load,
                               or a composite like 'rainbow@100,static:#ff0000@100~add|@wasd'
  brightness [0-3|0%-100%]     set or print hardware brightness
  winlock [on|off]             get or set Win-Lock state
  dpi [stage] [x] [y]          get or set mouse DPI (stage 1-5, x/y 100-26000)
  anglesnap [on|off]           get or set mouse angle snapping
  wheel [mode]                 set Control Wheel mode (volume|brightness|scroll|track|zoom)
  bindings                     print saved key bindings JSON
  bind <key> <action>          bind key (clear|disable|cycle-profile|profile:<n>|key:<code>)
  info                         device firmware, mode, brightness, polling rate
  keymap                       print active device keymap summary
  pollrate [hz]                set (125..8000) or print polling rate
  profiles                     list saved profiles
  profile save <name> [spec] [brightness]
                               save current look (or the given spec/brightness)
  profile apply <name>         apply a saved profile
  profile import <name> <file> import a ckb-next .ckb profile
  profile delete <name>        delete a saved profile
  help                         show this help"
    );
}

async fn connect_daemon_bus() -> Result<zbus::Connection, zbus::Error> {
    if let Ok(sys) = zbus::Connection::system().await {
        if let Ok(dbus) = zbus::fdo::DBusProxy::new(&sys).await {
            if let Ok(bus_name) = zbus::names::BusName::try_from("org.ckb.Rust.Daemon") {
                if dbus.name_has_owner(bus_name).await.unwrap_or(false) {
                    return Ok(sys);
                }
            }
        }
    }
    zbus::Connection::session().await
}

async fn connect() -> Result<DaemonProxy<'static>, Box<dyn std::error::Error>> {
    let conn = connect_daemon_bus().await?;
    // Leak the connection: the process exits shortly after, and zbus proxies
    // borrow it, so this keeps lifetimes simple for a CLI.
    let conn: &'static zbus::Connection = Box::leak(Box::new(conn));
    Ok(DaemonProxy::new(conn).await?)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("list");
    match cmd {
        "list" => {
            let devices = connect().await?.list_devices().await?;
            if devices.is_empty() {
                println!("no supported devices attached");
            }
            for (id, name, protocol, capabilities) in devices {
                println!("{id}  {name}  [{protocol}]  {capabilities}");
            }
        }
        "count" => println!("{}", connect().await?.device_count().await?),
        "use" => {
            let id = args.get(1).ok_or("usage: ckb-rust use <vid:pid>")?;
            println!("{}", connect().await?.set_active_device(id).await?);
        }
        "effect" => {
            let proxy = connect().await?;
            match args.get(1) {
                Some(spec) => println!("{}", proxy.set_effect(spec).await?),
                None => println!("{}", proxy.current_effect().await?),
            }
        }
        "brightness" => {
            let proxy = connect().await?;
            match args.get(1) {
                Some(raw) => {
                    if let Some(pct_str) = raw.strip_suffix('%') {
                        let pct: u8 = pct_str
                            .parse()
                            .map_err(|_| "usage: ckb-rust brightness <0-3|0%-100%>")?;
                        proxy.set_brightness_percent(pct).await?;
                        println!("{pct}%");
                    } else {
                        let level: u8 = raw
                            .parse()
                            .map_err(|_| "usage: ckb-rust brightness <0-3|0%-100%>")?;
                        proxy.set_brightness(level).await?;
                        println!("{level}");
                    }
                }
                None => println!("{}%", proxy.current_brightness_percent().await?),
            }
        }
        "wheel" => {
            let proxy = connect().await?;
            match args.get(1) {
                Some(mode) => {
                    proxy.set_wheel_mode(mode).await?;
                    println!("{mode}");
                }
                None => println!("{}", proxy.get_bindings().await?),
            }
        }
        "bindings" => {
            println!("{}", connect().await?.get_bindings().await?);
        }
        "bind" => {
            let key = args.get(1).ok_or("usage: ckb-rust bind <key> <action>")?;
            let action_str = args.get(2).ok_or("usage: ckb-rust bind <key> <action>")?;
            let proxy = connect().await?;
            if action_str == "clear" || action_str == "default" {
                proxy.clear_binding(key).await?;
                println!("cleared {key}");
            } else {
                let json = if action_str == "disable" {
                    r#"{"type":"disabled"}"#.to_string()
                } else if action_str == "cycle-profile" {
                    r#"{"type":"cycle_profile"}"#.to_string()
                } else if let Some(name) = action_str.strip_prefix("profile:") {
                    format!(r#"{{"type":"switch_profile","name":"{}"}}"#, name.replace('"', ""))
                } else if let Some(code_str) = action_str.strip_prefix("key:") {
                    let code: u16 = code_str.parse().map_err(|_| "key code must be a u16")?;
                    format!(r#"{{"type":"key","code":{code}}}"#)
                } else {
                    return Err("unknown action (use clear|disable|cycle-profile|profile:<n>|key:<code>)".into());
                };
                proxy.set_binding(key, &json).await?;
                println!("bound {key} -> {action_str}");
            }
        }
        "info" => {
            let proxy = connect().await?;
            let (app, bld, rate) = proxy.device_details().await?;
            let effect = proxy.current_effect().await?;
            let brightness = proxy.current_brightness_percent().await?;
            let (bat, _status) = proxy.battery_status().await.unwrap_or((0, 0));
            println!("firmware:   0x{app:04x}");
            println!("bootloader: 0x{bld:04x}");
            println!(
                "pollrate:   {}",
                poll_hz(rate)
                    .map(|hz| format!("{hz} Hz"))
                    .unwrap_or_else(|| format!("index {rate}"))
            );
            println!("brightness: {brightness}%");
            if bat > 0 {
                println!("battery:    {bat}%");
            }
            println!(
                "mode:       {}",
                if effect == "off" || effect.is_empty() {
                    "hardware"
                } else {
                    "software"
                }
            );
            println!("effect:     {effect}");
        }
        "winlock" => {
            let proxy = connect().await?;
            match args.get(1).map(String::as_str) {
                Some("on") | Some("1") | Some("true") => {
                    proxy.set_win_lock(true).await?;
                    println!("on");
                }
                Some("off") | Some("0") | Some("false") => {
                    proxy.set_win_lock(false).await?;
                    println!("off");
                }
                None => println!("{}", if proxy.get_win_lock().await? { "on" } else { "off" }),
                _ => {
                    eprintln!("usage: ckb-rust winlock [on|off]");
                    std::process::exit(2);
                }
            }
        }
        "dpi" => {
            let proxy = connect().await?;
            match (args.get(1), args.get(2), args.get(3)) {
                (None, _, _) => {
                    let (stage, x, y) = proxy.get_dpi().await?;
                    println!("stage {}  {}x{} DPI", stage + 1, x, y);
                }
                (Some(s), Some(x_str), y_opt) => {
                    let stage_1: u8 = s.parse().map_err(|_| "stage must be 1-5")?;
                    let stage = stage_1.saturating_sub(1);
                    let x: u16 = x_str.parse().map_err(|_| "x DPI must be 100-26000")?;
                    let y: u16 = match y_opt {
                        Some(ys) => ys.parse().map_err(|_| "y DPI must be 100-26000")?,
                        None => x,
                    };
                    proxy.set_dpi(stage, x, y).await?;
                    println!("stage {}  {}x{} DPI", stage + 1, x, y);
                }
                _ => {
                    eprintln!("usage: ckb-rust dpi [stage 1-5] [x] [y]");
                    std::process::exit(2);
                }
            }
        }
        "anglesnap" => {
            let proxy = connect().await?;
            match args.get(1).map(String::as_str) {
                Some("on") | Some("1") | Some("true") => {
                    proxy.set_angle_snap(true).await?;
                    println!("on");
                }
                Some("off") | Some("0") | Some("false") => {
                    proxy.set_angle_snap(false).await?;
                    println!("off");
                }
                None => println!("{}", if proxy.get_angle_snap().await? { "on" } else { "off" }),
                _ => {
                    eprintln!("usage: ckb-rust anglesnap [on|off]");
                    std::process::exit(2);
                }
            }
        }
        "keymap" => {
            let json = connect().await?.get_keymap().await?;
            if json.is_empty() {
                println!("no keymap available for active device");
            } else {
                println!("{json}");
            }
        }
        "pollrate" => {
            let proxy = connect().await?;
            match args.get(1) {
                Some(hz) => {
                    let hz: u32 = hz.parse().map_err(|_| "usage: ckb-rust pollrate <hz>")?;
                    proxy.set_poll_rate(hz).await?;
                    println!("{hz} Hz");
                }
                None => {
                    let (_, _, rate) = proxy.device_details().await?;
                    match poll_hz(rate) {
                        Some(hz) => println!("{hz} Hz"),
                        None => println!("index {rate}"),
                    }
                }
            }
        }
        "profiles" => {
            let profiles = connect().await?.list_profiles().await?;
            if profiles.is_empty() {
                println!("no saved profiles");
            }
            for (name, effect, brightness) in profiles {
                println!("{name}\t{brightness}\t{effect}");
            }
        }
        "profile" => {
            let sub = args.get(1).map(String::as_str).unwrap_or("");
            let proxy = connect().await?;
            match sub {
                "save" => {
                    let name = args
                        .get(2)
                        .ok_or("usage: ckb profile save <name> [spec] [brightness]")?;
                    let spec = match args.get(3) {
                        Some(spec) => spec.clone(),
                        None => proxy.current_effect().await?,
                    };
                    let brightness = match args.get(4) {
                        Some(b) => b.parse::<u8>().map_err(|_| "brightness must be 0-3")?,
                        None => proxy.current_brightness().await?,
                    };
                    let effect = proxy.save_profile(name, &spec, brightness).await?;
                    println!("saved '{name}': {effect} (brightness {brightness})");
                }
                "apply" => {
                    let name = args.get(2).ok_or("usage: ckb profile apply <name>")?;
                    let effect = proxy.apply_profile(name).await?;
                    println!("{effect}");
                }
                "import" => {
                    let name = args
                        .get(2)
                        .ok_or("usage: ckb profile import <name> <file.ckb>")?;
                    let path = args
                        .get(3)
                        .ok_or("usage: ckb profile import <name> <file.ckb>")?;
                    let contents = std::fs::read_to_string(path)?;
                    let effect = proxy.import_ckb_profile(name, &contents).await?;
                    println!("imported '{name}': {effect}");
                }
                "delete" => {
                    let name = args.get(2).ok_or("usage: ckb profile delete <name>")?;
                    proxy.delete_profile(name).await?;
                    println!("deleted '{name}'");
                }
                _ => {
                    eprintln!("usage: ckb profile <save|apply|delete> ...");
                    std::process::exit(2);
                }
            }
        }
        "help" | "--help" | "-h" => usage(),
        other => {
            eprintln!("unknown command: {other}");
            usage();
            std::process::exit(2);
        }
    }
    Ok(())
}

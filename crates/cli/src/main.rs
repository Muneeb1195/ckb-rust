//! ckb - command line client for the ckb daemon.
//!
//! Talks to `org.ckb.Daemon` over D-Bus; no device access from this process.

use zbus::proxy;

#[proxy(
    interface = "org.ckb.Daemon1",
    default_service = "org.ckb.Daemon",
    default_path = "/org/ckb/Daemon"
)]
trait Daemon {
    async fn list_devices(&self) -> zbus::Result<Vec<(String, String, String, String)>>;
    async fn device_count(&self) -> zbus::Result<u32>;
    async fn set_effect(&self, spec: &str) -> zbus::Result<String>;
    async fn current_effect(&self) -> zbus::Result<String>;
    async fn set_brightness(&self, level: u8) -> zbus::Result<()>;
}

fn usage() {
    println!(
        "usage: ckb <command>

commands:
  list                     list attached supported devices (default)
  count                    number of attached devices
  effect [spec]            set an effect (off, rainbow, static:#rrggbb, breathing:#rrggbb)
                           or print the current one
  brightness <0-3>         set hardware brightness
  help                     show this help"
    );
}

async fn connect() -> Result<DaemonProxy<'static>, Box<dyn std::error::Error>> {
    let conn = zbus::Connection::session().await?;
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
        "effect" => {
            let proxy = connect().await?;
            match args.get(1) {
                Some(spec) => println!("{}", proxy.set_effect(spec).await?),
                None => println!("{}", proxy.current_effect().await?),
            }
        }
        "brightness" => {
            let level: u8 = args
                .get(1)
                .and_then(|s| s.parse().ok())
                .ok_or("usage: ckb brightness <0-3>")?;
            connect().await?.set_brightness(level).await?;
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

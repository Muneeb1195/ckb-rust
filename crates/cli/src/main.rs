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
}

fn usage() {
    println!("usage: ckb <command>\n\ncommands:\n  list    list attached supported devices (default)\n  count   number of attached devices\n  help    show this help");
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("list");
    match cmd {
        "list" | "count" => {
            let conn = zbus::Connection::session().await?;
            let proxy = DaemonProxy::new(&conn).await?;
            if cmd == "count" {
                println!("{}", proxy.device_count().await?);
            } else {
                let devices = proxy.list_devices().await?;
                if devices.is_empty() {
                    println!("no supported devices attached");
                }
                for (id, name, protocol, capabilities) in devices {
                    println!("{id}  {name}  [{protocol}]  {capabilities}");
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

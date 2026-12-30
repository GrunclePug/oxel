//! Separate the background host's lifetime from either window. The file
//! lock on the world elects one writer if both windows start together.
use super::*;
use anyhow::Context;
use oxel_server::{Kind, Map, Scene};
use std::{
    fs,
    io::{BufRead, BufReader, Read},
    path::PathBuf,
    process::{Command, Stdio},
};

pub fn scene(key: &str) -> Result<Scene> {
    match key {
        "lake" => Ok(Scene {
            map: Map::Lake,
            create: || Domain::new_empty(crate::maps::lake::Lake),
            fittings: crate::maps::lakeside::jetty,
        }),
        "grounds" => Ok(Scene::GROUNDS),
        _ => anyhow::bail!("Select Grounds or Lake to play together"),
    }
}
pub fn craft(key: &str, map: Map) -> Result<Kind> {
    let kind = Kind::craft(key).context("Choose a vehicle, boat or person")?;
    ensure!(!kind.boat() || map == Map::Lake, "Choose Lake for a boat");
    Ok(kind)
}
fn folder() -> Result<PathBuf> {
    let dir = crate::tuning::config()
        .context("no settings directory")?
        .join("together");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}
pub fn host(key: &str) -> Result<()> {
    let scene = scene(key)?;
    let dir = folder()?;
    oxel_server::local(
        &dir.join(format!("{key}.world")),
        &dir.join(format!("{key}.port")),
        scene,
    )
}

pub fn address(key: &str) -> Result<SocketAddrV4> {
    let file = folder()?.join(format!("{key}.port"));
    let at: SocketAddrV4 = fs::read_to_string(file)?.trim().parse()?;
    ensure!(*at.ip() == std::net::Ipv4Addr::LOCALHOST && at.port() != 0);
    Ok(at)
}

pub fn enter(key: &str, kind: Kind) -> Result<Game> {
    Game::connect(start(key)?, None, 0, scene(key)?.map, kind, true)
}

pub fn start(key: &str) -> Result<SocketAddrV4> {
    scene(key)?;
    // Serialize simultaneous launches only through publication. Never
    // hold the lock while waiting for the second camera's input.
    let gate = fs::File::create(folder()?.join(format!("{key}.start")))?;
    gate.lock()?;
    if let Ok(at) = address(key)
        && Client::connect(at).is_ok()
    {
        return Ok(at);
    }
    let mut host = Command::new(std::env::current_exe()?)
        .args(["--local-host", "--map", key])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
    let stdout = host.stdout.take().context("no host output")?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut pipe = BufReader::new(stdout.take(1024 * 1024));
        let mut line = String::new();
        while let Ok(n) = pipe.read_line(&mut line) {
            if n == 0 || line.contains(" on 127.0.0.1:") {
                break;
            }
            line.clear();
        }
        let _ = tx.send(());
        let _ = std::io::copy(&mut pipe, &mut std::io::sink());
        let _ = host.wait();
    });
    rx.recv_timeout(std::time::Duration::from_secs(30))
        .context("host start timed out")?;
    address(key)
}

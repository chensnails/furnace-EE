//! Windows ICMP measurements initiated by the agnet.
use furnace_protocol::ConnectivityObservation;
use std::{
    net::Ipv4Addr,
    os::windows::process::CommandExt,
    process::{Command, Output, Stdio},
    time::{Duration, Instant},
};

fn run(program: &str, args: &[&str], timeout: Duration) -> Option<Option<Output>> {
    let mut child = Command::new(program)
        .args(args)
        .creation_flags(0x08000000)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return Some(child.wait_with_output().ok()),
            Ok(None) if started.elapsed() < timeout => {
                std::thread::sleep(Duration::from_millis(50))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Some(None);
            }
        }
    }
}

fn gateway() -> Option<String> {
    let output = run(
        "powershell.exe",
        &[
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Get-NetRoute -AddressFamily IPv4 -DestinationPrefix '0.0.0.0/0' -ErrorAction SilentlyContinue | Where-Object { $_.NextHop -ne '0.0.0.0' } | Sort-Object RouteMetric,InterfaceMetric | Select-Object -First 1 -ExpandProperty NextHop",
        ],
        Duration::from_secs(5),
    )??;
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines()
        .find_map(|line| line.trim().parse::<Ipv4Addr>().ok())
        .map(|ip| ip.to_string())
}

fn ping(target: &str, address: String) -> Option<ConnectivityObservation> {
    let observed_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let output = run(
        "ping.exe",
        &["-n", "1", "-w", "1000", &address],
        Duration::from_secs(5),
    )?;
    // Windows may print an unreachable reply even when ping.exe returns zero.
    let text = output
        .map(|output| String::from_utf8_lossy(&output.stdout).to_ascii_lowercase())
        .unwrap_or_default();
    let reply = text.lines().find(|line| line.contains("ttl="));
    let success = reply.is_some();
    let latency_ms = reply.and_then(|line| {
        let before = line.split("ttl=").next()?;
        let ms = before.rfind("ms")?;
        let prefix = &before[..ms];
        let digits = prefix.trim_end_matches(|c: char| c.is_ascii_digit());
        let value: f64 = prefix[digits.len()..].parse().ok()?;
        Some(if digits.ends_with('<') {
            value / 2.0
        } else {
            value
        })
    });
    Some(ConnectivityObservation {
        target: target.into(),
        address,
        observed_at,
        success,
        latency_ms,
    })
}

pub fn collect(server_url: &str) -> Vec<ConnectivityObservation> {
    let host = reqwest::Url::parse(server_url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned));
    let gateway = gateway();
    let targets = [
        ("server", host),
        ("gateway", gateway),
        ("internet", Some("news.qq.com".into())),
    ];
    std::thread::scope(|scope| {
        let jobs: Vec<_> = targets
            .into_iter()
            .filter_map(|(kind, address)| {
                address.map(|value| scope.spawn(move || ping(kind, value)))
            })
            .collect();
        jobs.into_iter()
            .filter_map(|job| job.join().ok().flatten())
            .collect()
    })
}

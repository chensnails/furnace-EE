//! Windows ICMP measurements initiated by the agnet.
use furnace_protocol::ConnectivityObservation;
use std::{
    net::{Ipv4Addr, TcpStream, ToSocketAddrs},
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

fn tcp_reachable(address: &str, port: u16) -> Option<f64> {
    let socket = format!("{address}:{port}").to_socket_addrs().ok()?.next()?;
    let started = Instant::now();
    TcpStream::connect_timeout(&socket, Duration::from_millis(1200)).ok()?;
    Some(started.elapsed().as_secs_f64() * 1000.0)
}

fn ping(target: &str, address: String, tcp_port: Option<u16>) -> Option<ConnectivityObservation> {
    let observed_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let output = run(
        "ping.exe",
        &["-n", "3", "-w", "1000", &address],
        Duration::from_secs(7),
    )?;
    // Windows may print an unreachable reply even when ping.exe returns zero.
    let text = output
        .map(|output| String::from_utf8_lossy(&output.stdout).to_ascii_lowercase())
        .unwrap_or_default();
    let delays: Vec<f64> = text
        .lines()
        .filter(|line| line.contains("ttl="))
        .filter_map(|line| {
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
        })
        .collect();
    let icmp_successes = delays.len() as u8;
    let tcp = tcp_port.and_then(|port| {
        if icmp_successes == 0 {
            tcp_reachable(&address, port)
        } else {
            None
        }
    });
    let success = icmp_successes > 0 || tcp.is_some();
    let latency_ms = if !delays.is_empty() {
        Some(delays.iter().sum::<f64>() / delays.len() as f64)
    } else {
        tcp
    };
    Some(ConnectivityObservation {
        target: target.into(),
        address,
        observed_at,
        success,
        latency_ms,
        attempts: 3,
        successful_attempts: if icmp_successes > 0 {
            icmp_successes
        } else {
            tcp.is_some() as u8
        },
        method: if icmp_successes > 0 {
            "icmp".into()
        } else if tcp.is_some() {
            "tcp".into()
        } else {
            "icmp+tcp".into()
        },
    })
}

pub fn collect(server_url: &str) -> Vec<ConnectivityObservation> {
    let server = reqwest::Url::parse(server_url).ok().and_then(|url| {
        url.host_str()
            .map(str::to_owned)
            .map(|host| (host, url.port_or_known_default().unwrap_or(8787)))
    });
    let gateway = gateway();
    let targets = [
        (
            "server",
            server.as_ref().map(|v| v.0.clone()),
            server.as_ref().map(|v| v.1),
        ),
        ("gateway", gateway, None),
        ("internet", Some("news.qq.com".into()), Some(443)),
    ];
    std::thread::scope(|scope| {
        let jobs: Vec<_> = targets
            .into_iter()
            .filter_map(|(kind, address, port)| {
                address.map(|value| scope.spawn(move || ping(kind, value, port)))
            })
            .collect();
        jobs.into_iter()
            .filter_map(|job| job.join().ok().flatten())
            .collect()
    })
}

use std::fs;
use std::process::Command;

pub fn run(args: &[String]) -> Result<(), String> {
    let mut auth_key_file = None;
    let mut tag = None;
    let mut tailscale = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--auth-key-file" | "--tag" | "--tailscale" => {
                let flag = args[index].as_str();
                let value = args.get(index + 1).ok_or_else(|| format!("missing value for {flag}"))?;
                match flag {
                    "--auth-key-file" => auth_key_file = Some(value.clone()),
                    "--tag" => tag = Some(value.clone()),
                    "--tailscale" => tailscale = Some(value.clone()),
                    _ => unreachable!(),
                }
                index += 2;
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    let (Some(auth_key_file), Some(tag), Some(tailscale)) = (auth_key_file, tag, tailscale) else {
        return Err("required arguments: --auth-key-file, --tag, --tailscale".to_string());
    };

    let output = Command::new(&tailscale)
        .args(["status", "--json", "--peers=false"])
        .output()
        .map_err(|_| "tailscale status failed".to_string())?;
    if !output.status.success() {
        return Err("tailscale status failed".to_string());
    }
    let status: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|_| "invalid tailscale status response".to_string())?;
    let backend = status
        .get("BackendState")
        .and_then(|value| value.as_str())
        .unwrap_or("");
    if backend.is_empty() {
        return Err("invalid tailscale status response: missing BackendState".to_string());
    }
    let online = status
        .get("Self")
        .and_then(|value| value.get("Online"))
        .and_then(|value| value.as_bool())
        .unwrap_or(false);
    let auth_url = status
        .get("AuthURL")
        .and_then(|value| value.as_str())
        .unwrap_or("");

    let mut re_register = false;
    match backend {
        "Running" => {
            if online && auth_url.is_empty() {
                println!("tailnet registration healthy: {tag} is online");
                return Ok(());
            }
            re_register = true;
        }
        "NeedsLogin" | "NeedsMachineAuth" | "Stopped" => re_register = true,
        "NoState" | "Starting" => {
            println!("tailscaled backend is {backend}; deferring to the next timer");
            return Ok(());
        }
        _ => {
            eprintln!("unsupported tailscale BackendState: {backend}");
            return Ok(());
        }
    }

    if !re_register {
        return Ok(());
    }
    let key = match fs::read_to_string(&auth_key_file) {
        Ok(contents) => contents.trim_end_matches(['\n', '\r']).to_owned(),
        Err(_) => String::new(),
    };
    if key.is_empty() {
        return Err(format!("Tailscale auth credential missing or empty: {auth_key_file}"));
    }
    let auth_state = if auth_url.is_empty() { "absent" } else { "present" };
    println!("re-registering {tag}: BackendState={backend} Online={online} AuthURL={auth_state}");
    let auth_key = format!("--auth-key={key}?ephemeral=true&preauthorized=true");
    let advertise_tags = format!("--advertise-tags={tag}");
    let status = Command::new(&tailscale)
        .arg("up")
        .arg(auth_key)
        .arg(advertise_tags)
        .status()
        .map_err(|_| "tailscale up failed".to_string())?;
    if !status.success() {
        return Err("tailscale up failed".to_string());
    }
    Ok(())
}

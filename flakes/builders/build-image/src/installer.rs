use host_image_common::{
    build_image_paths, build_spec, build_uki, builder_input_paths, cleanup_paths, command_output,
    compress_image, copy_closure, copy_private, create_esp_image, create_root_image, mcopy_esp,
    parse_flags, parse_partition_starts, prepare_guest_root, publish_output,
    read_pki_from_1password, register_guest_closure, run_image_builder, run_tool, sha256_output,
    sign_artifact, tool_env, validate_pem, write_image_info, write_partition, write_private,
    FlagParse, PathSet, Result, TempDir,
};
use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use crate::VERSION;

const ESP_BYTES: u64 = 512 * 1024 * 1024;

fn host_usage() -> String {
    format!(
        "build-image installer {VERSION}\n\
Build a signed live NixOS installer/flasher disk image for x86_64-linux and aarch64-linux.\n\
\n\
Usage:\n\
  build-image installer --pki-ref <op://vault/item> --output <path> [--system <system>] [--repo <dir>]\n\
\n\
Options:\n\
  --pki-ref <ref>  1Password item reference with db.key and db.pem fields/attachments\n\
  --output <path>  destination for the zstd-compressed disk image (must not exist)\n\
  --repo <dir>     repository worktree to evaluate (default: current directory)\n\
  -h, --help       show this help\n\
  -V, --version    show version\n\
\n\
The live image is built from configurations/installer in a disposable\n\
aarch64-linux nix-linux-builder VM. Signing keys are staged outside the Nix\n\
store and discarded after signing.\n"
    )
}

struct HostArgs {
    pki_ref: String,
    system: String,
    output: String,
    repo: String,
}

enum HostParse {
    Help,
    Version,
    Run(HostArgs),
}

fn parse_host_args(args: &[String]) -> Result<HostParse> {
    let mut values = match parse_flags(args, &["--pki-ref", "--system", "--output", "--repo"])? {
        FlagParse::Help => return Ok(HostParse::Help),
        FlagParse::Version => return Ok(HostParse::Version),
        FlagParse::Values(values) => values,
    };
    let system = values
        .remove("--system")
        .unwrap_or_else(|| "x86_64-linux".into());
    if !matches!(system.as_str(), "x86_64-linux" | "aarch64-linux") {
        return Err(format!(
            "--system must be x86_64-linux or aarch64-linux, got `{system}`"
        ));
    }
    Ok(HostParse::Run(HostArgs {
        pki_ref: values
            .remove("--pki-ref")
            .ok_or_else(|| "missing required --pki-ref".to_string())?,
        system,
        output: values
            .remove("--output")
            .ok_or_else(|| "missing required --output".to_string())?,
        repo: values.remove("--repo").unwrap_or_else(|| ".".into()),
    }))
}

pub fn host_main(args: &[String]) -> Result<()> {
    let args = match parse_host_args(args)? {
        HostParse::Help => {
            print!("{}", host_usage());
            return Ok(());
        }
        HostParse::Version => {
            println!("build-image installer {VERSION}");
            return Ok(());
        }
        HostParse::Run(a) => a,
    };

    let repo = fs::canonicalize(&args.repo)
        .map_err(|e| format!("cannot resolve --repo {}: {e}", args.repo))?;
    if !repo.join("flake.nix").is_file() {
        return Err(format!("--repo {} is not a flake checkout", repo.display()));
    }
    let nix_paths_file = repo.join("configurations/installer/image-paths.nix");
    if !nix_paths_file.is_file() {
        return Err(format!(
            "missing installer path expression: {}",
            nix_paths_file.display()
        ));
    }
    let output_path = PathBuf::from(&args.output);
    if fs::symlink_metadata(&output_path).is_ok() {
        return Err(format!(
            "refusing to overwrite existing output: {}",
            output_path.display()
        ));
    }

    let (key_data, aux_data) = read_pki_from_1password(&args.pki_ref)?;
    validate_pem(&key_data, "PRIVATE KEY-----", "db.key")?;
    validate_pem(&aux_data, "CERTIFICATE-----", "db.pem")?;
    let temp = TempDir::new("build-image-installer")?;
    let stage = temp.path.clone();
    for d in ["keys", "out", "build"] {
        fs::create_dir_all(stage.join(d))
            .map_err(|e| format!("cannot create stage dir {d}: {e}"))?;
    }
    let key_dst = stage.join("keys/db.key");
    let aux_dst = stage.join("keys/db.pem");
    let key_write = write_private(&key_dst, &key_data);
    let mut key_data = key_data;
    key_data.fill(0);
    key_write?;
    write_private(&aux_dst, &aux_data)?;

    eprintln!(
        "build-image[installer]: evaluating image inputs for {}",
        args.system
    );
    let paths_store = build_image_paths(
        &repo,
        &nix_paths_file,
        &[("system", OsStr::new(&args.system))],
    )?;
    let paths_text = fs::read_to_string(&paths_store)
        .map_err(|e| format!("cannot read path manifest {paths_store}: {e}"))?;
    let paths = PathSet::parse(&paths_text)?;
    let guest_path = paths.tool("guest", "bin/build-image")?;
    if !guest_path.is_file() {
        return Err(format!("guest binary missing: {}", guest_path.display()));
    }
    write_private(&stage.join("paths.txt"), paths_text.as_bytes())?;

    let input_paths = builder_input_paths(&paths);
    let guest_args = [
        "guest".to_string(),
        "installer".into(),
        "--paths".into(),
        "/build-info/paths.txt".into(),
        "--key".into(),
        "/build-info/keys/db.key".into(),
        "--cert".into(),
        "/build-info/keys/db.pem".into(),
        "--output".into(),
        "/build-info/out/installer.img.zst".into(),
    ];
    let spec = build_spec(&stage, &guest_path, &input_paths, &guest_args);
    let spec_path = stage.join("build.json");
    write_private(&spec_path, spec.as_bytes())?;

    eprintln!("build-image[installer]: building signed live installer in nix-linux-builder");
    run_image_builder(&spec_path)?;

    let built = stage.join("out/installer.img.zst");
    let meta = fs::metadata(&built)
        .map_err(|e| format!("image builder did not produce {}: {e}", built.display()))?;
    if meta.len() == 0 {
        return Err("image builder produced an empty image".into());
    }
    let manifest = fs::read_to_string(stage.join("out/IMAGE-INFO.txt"))
        .map_err(|e| format!("image builder did not produce IMAGE-INFO.txt: {e}"))?;
    let out_dir = output_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(out_dir)
        .map_err(|e| format!("cannot create output directory {}: {e}", out_dir.display()))?;
    publish_output(&built, &output_path)?;
    println!("{}", output_path.display());
    print!("{manifest}");
    if !manifest.ends_with('\n') {
        println!();
    }
    eprintln!("build-image[installer]: wrote {}", output_path.display());
    Ok(())
}

struct GuestArgs {
    paths: String,
    key: String,
    aux: String,
    output: String,
}

fn parse_guest_args(args: &[String]) -> Result<GuestArgs> {
    let mut values = match parse_flags(args, &["--paths", "--key", "--cert", "--output"])? {
        FlagParse::Help => return Err("internal guest mode".into()),
        FlagParse::Version => return Err("unknown guest argument `-V`".into()),
        FlagParse::Values(values) => values,
    };
    Ok(GuestArgs {
        paths: values.remove("--paths").ok_or("missing --paths")?,
        key: values.remove("--key").ok_or("missing --key")?,
        aux: values.remove("--cert").ok_or("missing --cert")?,
        output: values.remove("--output").ok_or("missing --output")?,
    })
}

pub fn guest_main(args: &[String]) -> Result<()> {
    let ga = parse_guest_args(args)?;
    let raw_paths = fs::read_to_string(&ga.paths)
        .map_err(|e| format!("cannot read paths manifest {}: {e}", ga.paths))?;
    let ps = PathSet::parse(&raw_paths)?;

    fs::create_dir_all("/run").map_err(|e| format!("cannot create /run: {e}"))?;
    let keys_dir = Path::new("/run/build-image-installer-keys");
    if fs::symlink_metadata(keys_dir).is_ok() {
        fs::remove_dir_all(keys_dir)
            .map_err(|e| format!("cannot clean {}: {e}", keys_dir.display()))?;
    }
    fs::DirBuilder::new()
        .mode(0o700)
        .create(keys_dir)
        .map_err(|e| format!("cannot create {}: {e}", keys_dir.display()))?;
    let key = keys_dir.join("db.key");
    let aux_path = keys_dir.join("db.pem");
    copy_private(Path::new(&ga.key), &key)?;
    copy_private(Path::new(&ga.aux), &aux_path)?;
    let _ = fs::remove_file(&ga.key);
    let _ = fs::remove_file(&ga.aux);

    let result = guest_build(&ga, &ps, &key, &aux_path);
    let _ = fs::remove_dir_all(keys_dir);
    if result.is_ok() {
        cleanup_guest_work();
    }
    result
}

fn cleanup_guest_work() {
    cleanup_paths(&[
        "/build/root",
        "/build/root.img",
        "/build/esp.img",
        "/build/disk.img",
        "/build/os-release",
        "/build/loader.conf",
        "/build/uki.unsigned.efi",
        "/build/systemd-bootx64.efi",
        "/build/repart.d",
        "/build/bin",
    ]);
}

fn guest_build(ga: &GuestArgs, ps: &PathSet, key: &Path, aux_path: &Path) -> Result<()> {
    let env = tool_env(ps);
    let work = Path::new("/build");
    let root = work.join("root");
    prepare_guest_root(
        ps,
        &root,
        &[
            "var", "etc", "tmp", "run", "boot", "proc", "sys", "dev", "opt", "root", "home",
        ],
    )?;

    eprintln!("build-image[installer]: copying installer closure into root image");
    copy_closure(ps, &root, &env)?;
    register_guest_closure(ps, &root, &env)?;

    eprintln!("build-image[installer]: building ext4 live root image");
    let root_img = work.join("root.img");
    create_root_image(ps, &root, &root_img, "nixos-installer", &env)?;

    let toplevel = ps.get_opt("toplevel").ok_or("missing toplevel")?;
    let version = ps.get_opt("version").ok_or("missing version")?;
    let params = ps.get_opt("kernelParams").ok_or("missing kernelParams")?;
    let kernel = ps.get_opt("kernel").ok_or("missing kernel")?;
    let initrd = ps.get_opt("initrd").ok_or("missing initrd")?;
    let stub = ps.get_opt("stub").ok_or("missing stub")?;
    let efi_arch = ps.get_opt("efiArch").ok_or("missing efiArch")?;
    let boot_efi_file = ps.get_opt("bootEfiFile").ok_or("missing bootEfiFile")?;
    let systemd_boot_file = ps
        .get_opt("systemdBootFile")
        .ok_or("missing systemdBootFile")?;
    let root_partition_type = ps
        .get_opt("rootPartitionType")
        .ok_or("missing rootPartitionType")?;
    let cmdline = format!("init={toplevel}/init {params}");
    let os_release = work.join("os-release");
    fs::write(
        &os_release,
        format!(
            "NAME=NixOS\nID=nixos\nIMAGE_ID=nixos\nIMAGE_VERSION=\"{version}\"\nVERSION_ID=\"26.11\"\nPRETTY_NAME=\"NixOS 26.11 installer (signed)\"\n"
        ),
    )
    .map_err(|e| format!("write os-release: {e}"))?;
    let unsigned_uki = work.join("uki.unsigned.efi");
    let signed_uki = work.join("nixos-installer.efi");
    build_uki(
        ps,
        kernel,
        initrd,
        &cmdline,
        &os_release,
        stub,
        efi_arch,
        &unsigned_uki,
        &env,
    )?;

    eprintln!("build-image[installer]: signing installer UKI and systemd-boot");
    sign_artifact(ps, key, aux_path, &unsigned_uki, &signed_uki, &env)?;
    let systemd_boot_src = ps.get_opt("systemdBoot").ok_or("missing systemdBoot")?;
    let signed_boot = work.join("systemd-bootx64.efi");
    sign_artifact(
        ps,
        key,
        aux_path,
        Path::new(systemd_boot_src),
        &signed_boot,
        &env,
    )?;

    eprintln!("build-image[installer]: building ESP");
    let esp_img = work.join("esp.img");
    create_esp_image(ps, &esp_img, ESP_BYTES, &env)?;
    mcopy_esp(
        ps,
        &esp_img,
        &signed_boot,
        &format!("::/EFI/BOOT/{boot_efi_file}"),
        &env,
    )?;
    mcopy_esp(
        ps,
        &esp_img,
        &signed_boot,
        &format!("::/EFI/systemd/{systemd_boot_file}"),
        &env,
    )?;
    mcopy_esp(
        ps,
        &esp_img,
        &signed_uki,
        "::/EFI/Linux/nixos-installer.efi",
        &env,
    )?;
    let loader_conf = work.join("loader.conf");
    fs::write(&loader_conf, "default nixos-installer*\ntimeout 3\n")
        .map_err(|e| format!("write loader.conf: {e}"))?;
    mcopy_esp(ps, &esp_img, &loader_conf, "::/loader/loader.conf", &env)?;

    eprintln!("build-image[installer]: creating GPT disk image");
    let repart_defs = work.join("repart.d");
    if fs::symlink_metadata(&repart_defs).is_ok() {
        fs::remove_dir_all(&repart_defs)
            .map_err(|e| format!("remove old repart definitions: {e}"))?;
    }
    fs::create_dir_all(&repart_defs).map_err(|e| format!("create repart definitions: {e}"))?;
    fs::write(
        repart_defs.join("00-esp.conf"),
        "[Partition]\nType=esp\nLabel=ESP\nSizeMinBytes=512M\nSizeMaxBytes=512M\n",
    )
    .map_err(|e| format!("write ESP repart definition: {e}"))?;
    fs::write(
        repart_defs.join("10-root.conf"),
        format!(
            "[Partition]\nType={root_partition_type}\nLabel=nixos-installer\nSizeMinBytes=8G\nSizeMaxBytes=8G\n"
        ),
    )
    .map_err(|e| format!("write root repart definition: {e}"))?;
    let disk = work.join("disk.img");
    if fs::symlink_metadata(&disk).is_ok() {
        fs::remove_file(&disk).map_err(|e| format!("remove old disk.img: {e}"))?;
    }
    let systemd_repart = ps.tool("systemd", "bin/systemd-repart")?;
    run_tool(
        &systemd_repart,
        &[
            &format!("--definitions={}", repart_defs.display()),
            "--empty=create",
            "--size=auto",
            "--offline=yes",
            "--dry-run=no",
            &disk.to_string_lossy(),
        ],
        &env,
    )?;
    let sfdisk = ps.tool("utilLinux", "bin/sfdisk")?;
    let dump = command_output(
        &sfdisk,
        &["--dump".into(), disk.to_string_lossy().into_owned()],
        &env,
        None,
    )?;
    let dump_text = String::from_utf8_lossy(&dump.stdout);
    let starts = parse_partition_starts(&dump_text, &disk, &[1, 2])?;
    let dd = ps.tool("coreutils", "bin/dd")?;
    for (part, file) in [(1u32, &esp_img), (2u32, &root_img)] {
        let start = starts
            .get(&part)
            .ok_or_else(|| format!("missing start sector for partition {part}"))?;
        write_partition(&dd, &disk, file, *start, &env)?;
    }
    run_tool(&ps.tool("coreutils", "bin/sync")?, &[], &env)?;

    eprintln!("build-image[installer]: compressing image");
    let out_path = PathBuf::from(&ga.output);
    let out_dir = compress_image(ps, &disk, &out_path, &env)?;
    let image_sha256 = sha256_output(ps, &out_path, &env)?;
    let info = format!(
        "kind=installer\nversion={version}\ncmdline={cmdline}\nimage_sha256={image_sha256}\nsigned=yes\n"
    );
    write_image_info(&out_dir, &info)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn parses_host_args_and_defaults_repo() {
        let parsed = parse_host_args(&args(&[
            "--pki-ref=op://Infrastructure/Hephaestus Secure Boot PKI",
            "--output",
            "/tmp/nixos-installer.img.zst",
        ]))
        .unwrap();
        match parsed {
            HostParse::Run(a) => {
                assert_eq!(a.pki_ref, "op://Infrastructure/Hephaestus Secure Boot PKI");
                assert_eq!(a.system, "x86_64-linux");
                assert_eq!(a.output, "/tmp/nixos-installer.img.zst");
                assert_eq!(a.repo, ".");
            }
            _ => panic!("expected run"),
        }
    }

    #[test]
    fn rejects_unknown_or_missing_host_args() {
        assert!(parse_host_args(&args(&["--bogus"])).is_err());
        assert!(parse_host_args(&args(&["--pki-ref", "op://v/i"])).is_err());
        assert!(parse_host_args(&args(&[
            "--pki-ref",
            "op://v/i",
            "--output",
            "o",
            "--system",
            "riscv64-linux"
        ]))
        .is_err());
        assert!(matches!(
            parse_host_args(&args(&[
                "--pki-ref",
                "op://v/i",
                "--output",
                "o",
                "--system",
                "aarch64-linux"
            ]))
            .unwrap(),
            HostParse::Run(a) if a.system == "aarch64-linux"
        ));
        assert!(parse_host_args(&args(&[
            "--pki-ref",
            "op://v/i",
            "--output",
            "o",
            "--output",
            "p"
        ]))
        .is_err());
        assert!(matches!(
            parse_host_args(&args(&["--help"])).unwrap(),
            HostParse::Help
        ));
        assert!(matches!(
            parse_host_args(&args(&["--version"])).unwrap(),
            HostParse::Version
        ));
    }

    #[test]
    fn parses_guest_args() {
        let ga = parse_guest_args(&args(&[
            "--paths",
            "/build-info/paths.txt",
            "--key=/build-info/keys/db.key",
            "--cert",
            "/build-info/keys/db.pem",
            "--output",
            "/build-info/out/installer.img.zst",
        ]))
        .unwrap();
        assert_eq!(ga.paths, "/build-info/paths.txt");
        assert_eq!(ga.key, "/build-info/keys/db.key");
        assert_eq!(ga.aux, "/build-info/keys/db.pem");
        assert_eq!(ga.output, "/build-info/out/installer.img.zst");
        assert!(parse_guest_args(&args(&["--key", "k"])).is_err());
    }

    #[test]
    fn build_spec_carries_guest_command_and_share_dirs() {
        let spec = build_spec(
            Path::new("/tmp/stage"),
            Path::new("/nix/store/guest/bin/build-image"),
            &["/nix/store/tool".to_string()],
            &[
                "guest".to_string(),
                "installer".into(),
                "--paths".into(),
                "/build-info/paths.txt".into(),
                "--key".into(),
                "/build-info/keys/db.key".into(),
                "--cert".into(),
                "/build-info/keys/db.pem".into(),
                "--output".into(),
                "/build-info/out/installer.img.zst".into(),
            ],
        );
        assert!(spec.contains("\"system\": \"aarch64-linux\""));
        assert!(spec.contains("\"builder\": \"/nix/store/guest/bin/build-image\""));
        assert!(spec.contains("\"args\": [\"guest\", \"installer\""));
        assert!(spec.contains("\"topTmpDir\": \"/tmp/stage\""));
        assert!(spec.contains("\"tmpDir\": \"/tmp/stage/build\""));
    }
}

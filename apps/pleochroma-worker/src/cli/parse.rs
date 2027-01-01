//! The actual argument-parsing logic: [`parse`] and one `parse_*` function per
//! subcommand (and cert sub-subcommand).
//!
//! # Why `Result<_, String>`, not a typed error
//!
//! Unlike `crate::pki`/`crate::enroll`, every error here is terminal, user-facing CLI
//! diagnostic text -- `main.rs` prints it straight to stderr next to the relevant
//! `--help` page and exits; nothing ever matches on a parse failure's kind. A typed enum
//! would add a variant per malformed flag for no caller that needs one, so this module
//! keeps returning ready-to-print `String`s instead.

use super::{
    args::{
        CertClaimArgs, CertInitArgs, CertIssueClientArgs, CertIssueServerArgs, CertIssueTokenArgs,
        Command, ComputeMode, EngineChoice, HelpTopic, JoinArgs, RenderArgs, ServeArgs,
    },
    flags::reject_unknown,
    global::command_word,
    serve_flags::{default_serve_args, parse_serve_flags, serve_args_over},
    token_input::{SystemInput, TokenInput, resolve as resolve_token},
};
use pleochroma_net::{
    messages::{PeerRole, adaptive::PayloadChoice},
    pairing::MAX_ADDRS,
};
use std::{
    net::{IpAddr, SocketAddrV4},
    path::{Path, PathBuf},
};

impl HelpTopic {
    /// Resolves the `--help` page `argv` names, from the leading run of non-flag tokens (`argv[0]`,
    /// and `argv[1]` when `argv[0]` is `"cert"`) -- the same prefix [`parse`] dispatches on.
    ///
    /// An unrecognized or empty leading run resolves to [`HelpTopic::Root`] (or [`HelpTopic::Cert`]
    /// one level down): the page that lists the valid names.
    #[must_use]
    pub fn from_argv(argv: &[String]) -> Self {
        let mut leading = argv.iter().take_while(|a| !a.starts_with('-'));
        match leading.next().map(String::as_str) {
            Some("render") => Self::Render,
            Some("serve") => Self::Serve,
            Some("join") => Self::Join,
            Some("cert") => match leading.next().map(String::as_str) {
                Some("init") => Self::CertInit,
                Some("issue-server") => Self::CertIssueServer,
                Some("issue-client") => Self::CertIssueClient,
                Some("issue-token") => Self::CertIssueToken,
                Some("claim") => Self::CertClaim,
                _ => Self::Cert,
            },
            _ => Self::Root,
        }
    }
}

/// Parses `--only-gpu`/`--only-cpu` for one subcommand's flag loop: `flag` is whichever
/// of the two was just seen, `compute_mode` holds whatever the same loop already parsed.
/// Errors if the two conflict; repeating the same flag is fine (idempotent).
fn parse_compute_mode_flag(
    flag: ComputeMode,
    compute_mode: &mut Option<ComputeMode>,
) -> Result<(), String> {
    match compute_mode {
        Some(existing) if *existing != flag => Err(
            "--only-gpu and --only-cpu are mutually exclusive -- pass at most one (see --help)"
                .to_string(),
        ),
        _ => {
            *compute_mode = Some(flag);
            Ok(())
        }
    }
}

/// Resolves a subcommand's parsed (possibly absent) `--only-gpu`/`--only-cpu` flag to
/// a [`ComputeMode`]: `None` becomes [`ComputeMode::default`] (`Hybrid`). Rejects
/// `OnlyGpu` on a build without the `gpu` feature, where it would otherwise silently
/// behave like `OnlyCpu`.
pub(super) fn resolve_compute_mode(
    compute_mode: Option<ComputeMode>,
) -> Result<ComputeMode, String> {
    let mode = compute_mode.unwrap_or_default();
    if matches!(mode, ComputeMode::OnlyGpu) && !cfg!(feature = "gpu") {
        return Err(
            "--only-gpu requires this binary to be built with the `gpu` feature -- \
             without it, there is no GPU path for this worker to ever route through \
             (see --help)"
                .to_string(),
        );
    }
    Ok(mode)
}

/// The one line `--version` prints: the program name and its version.
#[must_use]
pub fn version_line() -> String {
    format!("pleochroma-worker {}", env!("CARGO_PKG_VERSION"))
}

/// Whether `argv` (global flags already taken out) is a plain version request.
///
/// `--version` or `-V`, with at most the start-up switches (`--no-update-check`, `--radv-workaround
/// <value>`) before it, and no `--help`. `main` answers it before anything else starts, so standard
/// output holds the version line and nothing else.
#[must_use]
pub fn wants_version(argv: &[String]) -> bool {
    early_word(argv).is_some_and(|word| word == "--version" || word == "-V")
}

/// Whether `argv` (global flags already taken out) is a plain license request.
///
/// `--licenses` under the same rule as [`wants_version`]: at most the start-up switches before it,
/// and no `--help`. `main` answers it before anything else starts, so standard output holds the
/// license text and nothing else.
#[must_use]
pub fn wants_licenses(argv: &[String]) -> bool {
    early_word(argv).is_some_and(|word| word == "--licenses")
}

/// The first word of `argv` that is not a start-up switch (`--no-update-check`,
/// `--radv-workaround <value>`); `None` when there is none or the line asks for help.
fn early_word(argv: &[String]) -> Option<&str> {
    if argv.iter().any(|a| a == "-h" || a == "--help") {
        return None;
    }
    command_word(argv)
}

/// Parses `argv` (without the program name).
///
/// `--version`/`-V` as the first argument gives [`Command::Version`] (`main` answers it earlier
/// still, see [`wants_version`]).
///
/// `-h`/`--help` anywhere in the arguments short-circuits to [`Command::Help`], even if
/// other required flags are missing. The [`HelpTopic`] is resolved by
/// [`HelpTopic::from_argv`], so `cert claim --help` reaches the claim page specifically.
///
/// # Errors
///
/// Returns a human-readable message (never a usage string -- callers print the
/// relevant `--help` page separately) describing the first thing wrong with `argv`.
pub fn parse(argv: &[String]) -> Result<Command, String> {
    if argv.is_empty() || argv.iter().any(|a| a == "-h" || a == "--help") {
        return Ok(Command::Help(HelpTopic::from_argv(argv)));
    }
    match argv[0].as_str() {
        "--version" | "-V" => Ok(Command::Version),
        "--licenses" => Ok(Command::Licenses),
        "render" => parse_render(&argv[1..]).map(Command::Render),
        "serve" => parse_serve(&argv[1..]).map(|args| Command::Serve(Box::new(args))),
        "join" => parse_join(&argv[1..]).map(Command::Join),
        "cert" => parse_cert(&argv[1..]),
        other => Err(format!(
            "unknown subcommand {other:?} (expected \"render\", \"serve\", \"join\", or \"cert\"; see --help)"
        )),
    }
}

fn parse_cert(args: &[String]) -> Result<Command, String> {
    if args.is_empty() {
        return Err(
            "\"cert\" requires a sub-subcommand: \"init\", \"issue-server\", \"issue-client\", \
                    \"issue-token\", or \"claim\" (see --help)"
                .to_string(),
        );
    }
    match args[0].as_str() {
        "init" => parse_cert_init(&args[1..]).map(Command::CertInit),
        "issue-server" => parse_cert_issue_server(&args[1..]).map(Command::CertIssueServer),
        "issue-client" => parse_cert_issue_client(&args[1..]).map(Command::CertIssueClient),
        "issue-token" => parse_cert_issue_token(&args[1..]).map(Command::CertIssueToken),
        "claim" => parse_cert_claim(&args[1..]).map(Command::CertClaim),
        other => Err(format!(
            "unknown \"cert\" sub-subcommand {other:?} (expected \"init\", \"issue-server\", \"issue-client\", \
             \"issue-token\", or \"claim\"; see --help)"
        )),
    }
}

fn parse_cert_init(args: &[String]) -> Result<CertInitArgs, String> {
    reject_unknown("cert init", args)?;
    let mut dir = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--dir" => {
                i += 1;
                dir = Some(PathBuf::from(arg_at(args, i, "--dir")?));
            }
            other => {
                return Err(format!(
                    "unknown flag {other:?} for \"cert init\" (see --help)"
                ));
            }
        }
        i += 1;
    }
    Ok(CertInitArgs {
        dir: dir.ok_or_else(|| "\"cert init\" requires --dir <path>".to_string())?,
    })
}

fn parse_cert_issue_server(args: &[String]) -> Result<CertIssueServerArgs, String> {
    reject_unknown("cert issue-server", args)?;
    let mut dir = None;
    let mut hosts = Vec::new();
    let mut ips = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--dir" => {
                i += 1;
                dir = Some(PathBuf::from(arg_at(args, i, "--dir")?));
            }
            "--host" => {
                i += 1;
                hosts.push(arg_at(args, i, "--host")?.to_string());
            }
            "--ip" => {
                i += 1;
                let raw = arg_at(args, i, "--ip")?;
                ips.push(
                    raw.parse::<IpAddr>()
                        .map_err(|_| format!("--ip expects an IP address, got {raw:?}"))?,
                );
            }
            other => {
                return Err(format!(
                    "unknown flag {other:?} for \"cert issue-server\" (see --help)"
                ));
            }
        }
        i += 1;
    }
    Ok(CertIssueServerArgs {
        dir: dir.ok_or_else(|| "\"cert issue-server\" requires --dir <path>".to_string())?,
        hosts,
        ips,
    })
}

fn parse_cert_issue_client(args: &[String]) -> Result<CertIssueClientArgs, String> {
    reject_unknown("cert issue-client", args)?;
    let mut dir = None;
    let mut name = None;
    let mut out = None;
    let mut role = PeerRole::Viewer;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--dir" => {
                i += 1;
                dir = Some(PathBuf::from(arg_at(args, i, "--dir")?));
            }
            "--name" => {
                i += 1;
                name = Some(arg_at(args, i, "--name")?.to_string());
            }
            "--out" => {
                i += 1;
                out = Some(PathBuf::from(arg_at(args, i, "--out")?));
            }
            "--role" => {
                i += 1;
                role = parse_role(arg_at(args, i, "--role")?)?;
            }
            other => {
                return Err(format!(
                    "unknown flag {other:?} for \"cert issue-client\" (see --help)"
                ));
            }
        }
        i += 1;
    }
    Ok(CertIssueClientArgs {
        dir: dir.ok_or_else(|| "\"cert issue-client\" requires --dir <path>".to_string())?,
        name: name.ok_or_else(|| "\"cert issue-client\" requires --name <label>".to_string())?,
        out: out.ok_or_else(|| "\"cert issue-client\" requires --out <path>".to_string())?,
        role,
    })
}

fn parse_cert_issue_token(args: &[String]) -> Result<CertIssueTokenArgs, String> {
    reject_unknown("cert issue-token", args)?;
    let mut ca = None;
    let mut admin_addr = None;
    let mut name = None;
    let mut role = PeerRole::Viewer;
    let mut addresses: Vec<SocketAddrV4> = Vec::new();
    let mut no_qr = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--ca" => {
                i += 1;
                ca = Some(PathBuf::from(arg_at(args, i, "--ca")?));
            }
            "--admin-addr" => {
                i += 1;
                admin_addr = Some(arg_at(args, i, "--admin-addr")?.to_string());
            }
            "--name" => {
                i += 1;
                name = Some(arg_at(args, i, "--name")?.to_string());
            }
            "--role" => {
                i += 1;
                role = parse_token_role(arg_at(args, i, "--role")?)?;
            }
            "--address" => {
                i += 1;
                let address = parse_link_address(arg_at(args, i, "--address")?)?;
                if addresses.contains(&address) {
                    return Err(format!("--address {address} was given twice"));
                }
                if addresses.len() >= MAX_ADDRS {
                    return Err(format!(
                        "--address can be given at most {MAX_ADDRS} times (a pairing link holds \
                         up to {MAX_ADDRS} addresses)"
                    ));
                }
                addresses.push(address);
            }
            "--no-qr" => no_qr = true,
            other => {
                return Err(format!(
                    "unknown flag {other:?} for \"cert issue-token\" (see --help)"
                ));
            }
        }
        i += 1;
    }
    Ok(CertIssueTokenArgs {
        ca: ca.ok_or_else(|| "\"cert issue-token\" requires --ca <path>".to_string())?,
        admin_addr: admin_addr
            .ok_or_else(|| "\"cert issue-token\" requires --admin-addr <host:port>".to_string())?,
        name: name.ok_or_else(|| "\"cert issue-token\" requires --name <label>".to_string())?,
        role,
        addresses,
        no_qr,
    })
}

/// Parses `cert issue-token`'s `--role` value: `viewer`, `worker`, `monitor` or `admin`.
fn parse_token_role(raw: &str) -> Result<PeerRole, String> {
    match raw {
        "monitor" => Ok(PeerRole::Monitor),
        "admin" => Ok(PeerRole::Admin),
        other => parse_role(other).map_err(|_| {
            format!(
                "--role expects \"viewer\", \"worker\", \"monitor\" or \"admin\", got {other:?}"
            )
        }),
    }
}

/// Parses an `--address` value: an IPv4 address and a non-zero port (`192.168.1.20:7878`).
fn parse_link_address(raw: &str) -> Result<SocketAddrV4, String> {
    raw.parse::<SocketAddrV4>()
        .ok()
        .filter(|addr| addr.port() != 0)
        .ok_or_else(|| {
            format!(
                "--address expects an IPv4 address and port like 192.168.1.20:7878, got {raw:?}"
            )
        })
}

fn parse_cert_claim(args: &[String]) -> Result<CertClaimArgs, String> {
    parse_cert_claim_with(args, &SystemInput)
}

/// [`parse_cert_claim`] with the token sources given (a test supplies its own).
pub(super) fn parse_cert_claim_with(
    args: &[String],
    input: &dyn TokenInput,
) -> Result<CertClaimArgs, String> {
    reject_unknown("cert claim", args)?;
    let mut token = None;
    let mut token_file = None;
    let mut addr = None;
    let mut out = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--token" => {
                i += 1;
                token = Some(arg_at(args, i, "--token")?.to_string());
            }
            "--token-file" => {
                i += 1;
                token_file = Some(PathBuf::from(arg_at(args, i, "--token-file")?));
            }
            "--addr" => {
                i += 1;
                addr = Some(arg_at(args, i, "--addr")?.to_string());
            }
            "--out" => {
                i += 1;
                out = Some(PathBuf::from(arg_at(args, i, "--out")?));
            }
            other => {
                return Err(format!(
                    "unknown flag {other:?} for \"cert claim\" (see --help)"
                ));
            }
        }
        i += 1;
    }
    let token = resolve_token("cert claim", token, token_file, input)?;
    Ok(CertClaimArgs {
        token: token.ok_or_else(|| {
            "\"cert claim\" requires --token <token> (or --token - / --token-file <path>)"
                .to_string()
        })?,
        addr: addr.ok_or_else(|| "\"cert claim\" requires --addr <host:port>".to_string())?,
        out: out.ok_or_else(|| "\"cert claim\" requires --out <path>".to_string())?,
    })
}

/// Parses a `--role` value: `viewer` or `worker`.
fn parse_role(raw: &str) -> Result<PeerRole, String> {
    match raw {
        "viewer" => Ok(PeerRole::Viewer),
        "worker" => Ok(PeerRole::Worker),
        other => Err(format!(
            "--role expects \"viewer\" or \"worker\", got {other:?}"
        )),
    }
}

/// The value of `flag`, the word at `args[i]`.
///
/// A missing value is an error, and so is a word that starts with `--`: it is the next flag, and
/// taking it as the value would swallow it (`serve --db --no-library` would open a database
/// named `--no-library`). A single dash is fine: `--token -` reads the token from standard input.
pub(super) fn arg_at<'a>(args: &'a [String], i: usize, flag: &str) -> Result<&'a str, String> {
    let value = args
        .get(i)
        .map(String::as_str)
        .ok_or_else(|| format!("{flag} requires a value"))?;
    if value.starts_with("--") {
        return Err(format!("{flag} needs a value, not the flag {value}"));
    }
    Ok(value)
}

pub(super) fn parse_u32(flag: &str, raw: &str) -> Result<u32, String> {
    raw.parse::<u32>()
        .map_err(|_| format!("{flag} expects a non-negative integer, got {raw:?}"))
}

/// Checks the name `render --out` was given.
///
/// The picture is always written as a PNG, so a name with an extension other than `.png` (any case) is refused. A name without an extension is
/// fine; it is written as a PNG all the same.
///
/// `render_cmd::run` checks the same rule, so the window's Tools page (which does not parse a
/// command line) cannot get around it.
///
/// # Errors
///
/// A message naming the extension and what `--out` must be.
pub fn check_render_out(out: &Path) -> Result<(), String> {
    match out.extension() {
        Some(extension) if !extension.eq_ignore_ascii_case("png") => Err(format!(
            "--out must name a .png file (the picture is always written as a PNG), got {} \
             with the extension .{}",
            out.display(),
            extension.to_string_lossy()
        )),
        _ => Ok(()),
    }
}

fn parse_render(args: &[String]) -> Result<RenderArgs, String> {
    reject_unknown("render", args)?;
    let mut scene = None;
    let mut engine = None;
    let mut out = None;
    let mut width = None;
    let mut height = None;
    let mut samples = None;
    let mut threads = 0usize;
    let mut compute_mode = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--engine" => {
                i += 1;
                engine = Some(EngineChoice::from_flag(arg_at(args, i, "--engine")?)?);
            }
            "--scene" => {
                i += 1;
                scene = Some(PathBuf::from(arg_at(args, i, "--scene")?));
            }
            "--out" => {
                i += 1;
                out = Some(PathBuf::from(arg_at(args, i, "--out")?));
            }
            "--width" => {
                i += 1;
                width = Some(parse_u32("--width", arg_at(args, i, "--width")?)?);
            }
            "--height" => {
                i += 1;
                height = Some(parse_u32("--height", arg_at(args, i, "--height")?)?);
            }
            "--samples" => {
                i += 1;
                samples = Some(parse_u32("--samples", arg_at(args, i, "--samples")?)?);
            }
            "--threads" => {
                i += 1;
                threads = parse_u32("--threads", arg_at(args, i, "--threads")?)? as usize;
            }
            "--only-gpu" => parse_compute_mode_flag(ComputeMode::OnlyGpu, &mut compute_mode)?,
            "--only-cpu" => parse_compute_mode_flag(ComputeMode::OnlyCpu, &mut compute_mode)?,
            other => {
                return Err(format!(
                    "unknown flag {other:?} for \"render\" (see --help)"
                ));
            }
        }
        i += 1;
    }

    let out = out.ok_or_else(|| "\"render\" requires --out <path>".to_string())?;
    check_render_out(&out)?;
    let parsed = RenderArgs {
        engine,
        scene: scene.ok_or_else(|| "\"render\" requires --scene <path>".to_string())?,
        out,
        width: width.ok_or_else(|| "\"render\" requires --width <pixels>".to_string())?,
        height: height.ok_or_else(|| "\"render\" requires --height <pixels>".to_string())?,
        samples: samples.ok_or_else(|| "\"render\" requires --samples <count>".to_string())?,
        threads,
        compute_mode: resolve_compute_mode(compute_mode)?,
    };
    // Like `join`: a usage error with the page (status 2), not a run-time error.
    if !cfg!(feature = "worker") {
        return Err(
            "\"render\" needs a binary built with the `worker` feature -- this build has no \
             render capacity (see --help)"
                .to_string(),
        );
    }
    Ok(parsed)
}

/// `serve` over the command-line defaults (see [`serve_args_over`] for a settings file's).
fn parse_serve(args: &[String]) -> Result<ServeArgs, String> {
    serve_args_over(default_serve_args(), &parse_serve_flags(args)?)
}

/// `--payload-encoding`'s value: `auto`, `raw`, `lz4`, `zstd` or `zstd:LEVEL`.
pub(super) fn parse_payload_choice(raw: &str) -> Result<PayloadChoice, String> {
    raw.parse()
        .map_err(|e| format!("--payload-encoding: {e} (see --help)"))
}

fn parse_join(args: &[String]) -> Result<JoinArgs, String> {
    parse_join_with(args, &SystemInput)
}

/// [`parse_join`] with the token sources given (a test supplies its own).
pub(super) fn parse_join_with(args: &[String], input: &dyn TokenInput) -> Result<JoinArgs, String> {
    reject_unknown("join", args)?;
    let mut token: Option<String> = None;
    let mut token_file: Option<PathBuf> = None;
    let mut out = JoinArgs {
        coordinator: String::new(),
        cert_dir: PathBuf::from(super::DEFAULT_JOIN_CERT_DIR),
        slots: super::DEFAULT_JOIN_SLOTS,
        threads: 0,
        compute_mode: ComputeMode::default(),
        token: None,
        enroll_addr: None,
        payload_encoding: PayloadChoice::Auto,
    };
    let mut coordinator: Option<String> = None;
    let mut compute_mode = None;

    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        let value = |i: &mut usize| -> Result<String, String> {
            *i += 1;
            arg_at(args, *i, flag).map(str::to_string)
        };
        match flag {
            "--coordinator" => set_coordinator(&mut coordinator, value(&mut i)?)?,
            "--cert-dir" => out.cert_dir = PathBuf::from(value(&mut i)?),
            "--slots" => out.slots = parse_u32(flag, &value(&mut i)?)? as usize,
            "--threads" => out.threads = parse_u32(flag, &value(&mut i)?)? as usize,
            "--token" => token = Some(value(&mut i)?),
            "--token-file" => token_file = Some(PathBuf::from(value(&mut i)?)),
            "--enroll-addr" => out.enroll_addr = Some(value(&mut i)?),
            "--payload-encoding" => out.payload_encoding = parse_payload_choice(&value(&mut i)?)?,
            "--only-gpu" => parse_compute_mode_flag(ComputeMode::OnlyGpu, &mut compute_mode)?,
            "--only-cpu" => parse_compute_mode_flag(ComputeMode::OnlyCpu, &mut compute_mode)?,
            positional if !positional.starts_with('-') => {
                set_coordinator(&mut coordinator, positional.to_string())?;
            }
            other => return Err(format!("unknown flag {other:?} for \"join\" (see --help)")),
        }
        i += 1;
    }

    out.token = resolve_token("join", token, token_file, input)?;
    if !(1..=super::MAX_JOIN_SLOTS).contains(&out.slots) {
        return Err(format!(
            "--slots must be between 1 and {} (see --help)",
            super::MAX_JOIN_SLOTS
        ));
    }
    out.coordinator = coordinator.ok_or_else(|| {
        "\"join\" requires the coordinator's worker address (<host:port>, or --coordinator <host:port>)"
            .to_string()
    })?;
    if !cfg!(feature = "worker") {
        return Err(
            "\"join\" needs a binary built with the `worker` feature -- this build has no render \
             capacity to contribute (see --help)"
                .to_string(),
        );
    }
    out.compute_mode = resolve_compute_mode(compute_mode)?;
    Ok(out)
}

/// Records the coordinator address, refusing a second one (positional and
/// `--coordinator` together, or two positionals).
fn set_coordinator(slot: &mut Option<String>, addr: String) -> Result<(), String> {
    if slot.is_some() {
        return Err(
            "\"join\" takes exactly one coordinator address (positional or --coordinator)"
                .to_string(),
        );
    }
    *slot = Some(addr);
    Ok(())
}

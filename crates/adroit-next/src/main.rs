//! The adroit-next program.
//!
//! Named apart from the current Adroit's `adroit`, with its state under
//! `adroit-next`, so the two run side by side on one machine.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use adroit_protocol::session::AcpRevision;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "adroit-next", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Serve this machine's sessions to this user's clients.
    Serve {
        /// The server's state folder [default: $XDG_STATE_HOME/adroit-next,
        /// else ~/.local/state/adroit-next].
        #[arg(long)]
        state: Option<PathBuf>,
    },
    /// Run one session: its agent, its log, and every client that watches it.
    SessionHost {
        /// Where clients connect.
        #[arg(long)]
        socket: PathBuf,
        /// The session's log.
        #[arg(long)]
        log: PathBuf,
        /// About how many bytes the log keeps.
        #[arg(long, default_value_t = 64 << 20)]
        cap: u64,
        /// The directory the agent runs in [default: this one].
        #[arg(long)]
        cwd: Option<PathBuf>,
        /// The revision of ACP the agent speaks.
        #[arg(long, default_value_t = 2)]
        acp_protocol: u32,
        /// The ACP SDK release the agent is built with.
        #[arg(long)]
        acp_sdk: String,
        /// The agent program, speaking ACP on its standard input and output,
        /// and its arguments.
        #[arg(last = true, required = true)]
        agent: Vec<String>,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(e) => return fail(&e),
    };
    let result = match cli.command {
        Command::Serve { state } => {
            let Some(state) = state.or_else(|| {
                default_state(std::env::var_os("XDG_STATE_HOME"), std::env::var_os("HOME"))
            }) else {
                eprintln!("adroit-next: no state folder: set HOME or pass --state");
                return ExitCode::FAILURE;
            };
            runtime.block_on(adroit_server::serve::serve(
                state,
                Vec::new(),
                Default::default(),
            ))
        }
        Command::SessionHost {
            socket,
            log,
            cap,
            cwd,
            acp_protocol,
            acp_sdk,
            agent,
        } => runtime.block_on(adroit_session_host::run::run(
            adroit_session_host::run::Config {
                socket,
                log,
                cap,
                agent,
                cwd,
                acp: AcpRevision {
                    protocol: acp_protocol,
                    sdk: acp_sdk,
                },
            },
        )),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(&e),
    }
}

fn fail(error: &dyn std::fmt::Display) -> ExitCode {
    eprintln!("adroit-next: {error}");
    ExitCode::FAILURE
}

/// The server's state folder when none is given: under `XDG_STATE_HOME` when
/// it is an absolute path, as the XDG base directory rules ask, else under
/// `~/.local/state`.
fn default_state(xdg_state_home: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let base = xdg_state_home
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| home.map(|home| PathBuf::from(home).join(".local").join("state")))?;
    Some(base.join("adroit-next"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_folder_is_under_xdg_state_home_when_it_is_absolute() {
        assert_eq!(
            default_state(Some("/x/state".into()), Some("/home/me".into())),
            Some(PathBuf::from("/x/state/adroit-next"))
        );
    }

    #[test]
    fn a_relative_or_missing_xdg_state_home_falls_back_to_the_home_folder() {
        for xdg in [None, Some("relative".into()), Some("".into())] {
            assert_eq!(
                default_state(xdg, Some("/home/me".into())),
                Some(PathBuf::from("/home/me/.local/state/adroit-next"))
            );
        }
    }

    #[test]
    fn with_no_home_and_no_xdg_state_home_there_is_no_state_folder() {
        assert_eq!(default_state(None, None), None);
    }

    #[test]
    fn the_command_line_is_well_formed() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }
}

use std::process::ExitCode;
use std::{fmt::Display, sync::Arc};

use tokio::sync::Mutex;
use verification::Verify;

use crate::error::Result;
use crate::{
    CliOpts,
    cmd::{CmdResult, CmdState},
    config::MirrorOpts,
    context::Context,
    error::MirsError,
    metadata::repository::Repository,
    step::Step,
    verifier::Verifier,
};

pub type VerifyDynStep = Box<dyn Step<VerifyState, Result = VerifyResult>>;
pub type VerifyContext = Arc<Context<VerifyState>>;

pub mod verification;

#[derive(Debug)]
pub enum VerifyResult {
    Done {
        valid_files: u64,
        corrupt_files: u64,
        missing_files: u64,
    },
    Error(MirsError),
}

impl Display for VerifyResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VerifyResult::Done {
                valid_files,
                corrupt_files,
                missing_files,
            } => f.write_fmt(format_args!(
                "Ok: {valid_files} valid, {corrupt_files} corrupt, {missing_files} missing"
            )),
            VerifyResult::Error(e) => f.write_fmt(format_args!("Fail: {e}")),
        }
    }
}

impl CmdResult for VerifyResult {
    fn exit_code(&self) -> ExitCode {
        match self {
            VerifyResult::Done {
                corrupt_files: 1.., ..
            } => ExitCode::FAILURE,
            VerifyResult::Done {
                missing_files: 1.., ..
            } => ExitCode::FAILURE,
            VerifyResult::Done {
                missing_files: 0,
                corrupt_files: 0,
                ..
            } => ExitCode::SUCCESS,
            VerifyResult::Error(..) => ExitCode::FAILURE,
        }
    }
}

#[derive(Default)]
pub struct VerifyState {
    pub repo: Arc<Repository>,
    pub opts: Arc<MirrorOpts>,
    pub output: Arc<Mutex<VerifyOutput>>,
    pub verifier: Verifier,
}

impl Display for VerifyState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.opts.fmt(f)
    }
}
#[derive(Default)]
pub struct VerifyOutput {
    pub corrupt: u64,
    pub missing: u64,
    pub valid: u64,
}

impl CmdState for VerifyState {
    type Result = VerifyResult;

    async fn finalize(&self) -> Self::Result {
        let output = self.output.lock().await;

        VerifyResult::Done {
            valid_files: output.valid,
            corrupt_files: output.corrupt,
            missing_files: output.missing,
        }
    }

    async fn finalize_with_result(&self, result: Self::Result) -> Self::Result {
        result
    }
}

impl Context<VerifyState> {
    fn create_steps() -> Vec<VerifyDynStep> {
        vec![Box::new(Verify)]
    }

    pub fn create(
        opts: Vec<MirrorOpts>,
        cli_opts: Arc<CliOpts>,
        print: bool,
    ) -> Result<Vec<(VerifyContext, Vec<VerifyDynStep>)>> {
        let verifier = Verifier::build(cli_opts.dl_threads, print);

        opts.into_iter()
            .map(|o| {
                let repo = Arc::new(Repository::build(&o, &cli_opts)?);

                let steps = Self::create_steps();

                let state = VerifyState {
                    repo,
                    opts: Arc::new(o),
                    verifier: verifier.clone(),
                    ..Default::default()
                };

                Ok((
                    Context::build(state, cli_opts.clone(), verifier.progress()),
                    steps,
                ))
            })
            .collect::<Result<Vec<(_, _)>>>()
    }
}

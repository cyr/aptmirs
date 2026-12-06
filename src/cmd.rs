use std::process::ExitCode;
use std::{fmt::Display, sync::Arc};

use clap::Parser;

use crate::apt_auth::AptAuth;
use crate::context::Context;
use crate::error::Result;
use crate::log;
use crate::prune::PruneState;
use crate::verify::VerifyState;
use crate::{CliOpts, config::MirrorOpts, pgp::PgpKeyStore};
use crate::{
    mirror::MirrorState,
    step::{Step, StepResult},
};

pub type DynStep<T, R> = Box<dyn Step<T, Result = R>>;
pub type ArcContext<T> = Arc<Context<T>>;
pub type ContextWithSteps<T, R> = (ArcContext<T>, Vec<DynStep<T, R>>);

#[derive(Parser, Clone, Copy)]
#[command()]
pub enum Cmd {
    /// Mirrors the configured repositories. If no command is specified, this is the default behavior.
    Mirror {
        #[clap(
            short,
            long,
            help = "Set the mtime of all downloaded files to the Date field in the Release"
        )]
        mtime: bool,
    },
    /// Verifies the downloaded mirror(s) against the mirror configuration and outputs a report
    Verify {
        #[clap(short, long, help = "Prints the files that are missing or corrupt")]
        print: bool,
    },
    /// Removes unreferenced files in the downloaded mirror(s)  
    Prune {
        #[clap(
            short,
            long,
            help = "Prints the files that the prune operation would delete"
        )]
        dry_run: bool,
    },
}

impl Default for Cmd {
    fn default() -> Self {
        Cmd::Mirror { mtime: false }
    }
}

impl Display for Cmd {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Cmd::Mirror { .. } => f.write_str("Mirroring"),
            Cmd::Verify { .. } => f.write_str("Verifying"),
            Cmd::Prune { .. } => f.write_str("Pruning"),
        }
    }
}

impl Cmd {
    pub async fn execute(
        self,
        opts: Vec<MirrorOpts>,
        cli_opts: Arc<CliOpts>,
        pgp_key_store: Arc<PgpKeyStore>,
        apt_auth: Vec<AptAuth>,
    ) -> Result<ExitCode> {
        let exit_code = match self {
            Cmd::Mirror { mtime } => {
                let ctxs =
                    Context::<MirrorState>::create(opts, cli_opts, pgp_key_store, mtime, apt_auth)?;
                self.run_all(ctxs).await
            }
            Cmd::Prune { dry_run } => {
                let ctxs = Context::<PruneState>::create(opts, cli_opts, dry_run)?;
                self.run_all(ctxs).await
            }
            Cmd::Verify { print } => {
                let ctxs = Context::<VerifyState>::create(opts, cli_opts, print)?;
                self.run_all(ctxs).await
            }
        };

        Ok(exit_code)
    }

    async fn run<T: CmdState<Result = R>, R: CmdResult>(
        self,
        ctx: ArcContext<T>,
        steps: Vec<DynStep<T, R>>,
    ) -> R {
        ctx.progress.reset();

        ctx.progress.set_total_steps(steps.len());

        for step in steps {
            ctx.next_step(step.step_name()).await;

            match step.execute(ctx.clone()).await {
                Ok(StepResult::Continue) => (),
                Ok(StepResult::End(result)) => return ctx.state.finalize_with_result(result).await,
                Err(e) => return ctx.state.finalize_with_result(step.error(e)).await,
            }
        }

        ctx.state.finalize().await
    }

    async fn run_all<T: CmdState<Result = R>, R: CmdResult>(
        self,
        ctxs: Vec<ContextWithSteps<T, R>>,
    ) -> ExitCode {
        let mut exit_code = ExitCode::SUCCESS;

        for (ctx, steps) in ctxs {
            log(format!("{self} {}", ctx.state));
            let result = self.run(ctx, steps).await;

            let res_exit_code = result.exit_code();

            if res_exit_code == ExitCode::FAILURE {
                exit_code = res_exit_code;
            }

            log(result.to_string());
        }

        exit_code
    }
}

pub trait CmdResult: Display {
    fn exit_code(&self) -> ExitCode;
}

pub trait CmdState: Display + Sized {
    type Result;

    async fn finalize(&self) -> Self::Result;
    async fn finalize_with_result(&self, result: Self::Result) -> Self::Result;
}

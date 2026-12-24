#![expect(clippy::print_stdout, clippy::print_stderr)]

use std::process::ExitCode;

use pico_args::Arguments;
use robusta_conformance::{TestRunner, args, render, render_corpus};

fn main() -> ExitCode {
    let args = match args::parse(Arguments::from_env()) {
        Ok(args) => args,
        Err(error) => {
            eprintln!("robusta_conformance: {error}");
            return ExitCode::from(2);
        }
    };

    let corpus = !args.corpus.is_empty();
    let result = TestRunner::new(args).and_then(|runner| {
        if corpus {
            runner.run_corpus().map(|report| (render_corpus(&report), report.passed()))
        } else {
            runner.run().map(|report| (render(&report), report.passed()))
        }
    });
    match result {
        Ok((text, passed)) => {
            print!("{text}");
            if passed { ExitCode::SUCCESS } else { ExitCode::FAILURE }
        }
        Err(error) => {
            eprintln!("robusta_conformance: {error}");
            ExitCode::from(2)
        }
    }
}

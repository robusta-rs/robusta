use robusta_allocator::{Allocator, AllocatorPool};
use robusta_benchmark::{BenchmarkId, Criterion, criterion_group, criterion_main};
use robusta_formatter::Options;
use robusta_parser::Source;
use robusta_tasks_common::{TestFiles, fixtures_dir};

fn bench_pipeline(criterion: &mut Criterion) {
    let mut group = criterion.benchmark_group("pipeline");
    for file in TestFiles::minimal().files() {
        let options = Options::default();
        let mut allocator = Allocator::new();
        group.bench_function(BenchmarkId::from_parameter(file.file_name), |b| {
            // Complete parse-and-format CPU pipeline: parse (including lexing),
            // then format. Source reading is measured separately below because
            // filesystem latency is not CPU work.
            b.iter_with_setup_wrapper(|runner| {
                allocator.reset();
                // Do not include copying source text into the arena in the benchmark.
                let source = Source::from_str(file.source_text, &allocator);
                runner.run(|| {
                    let parsed = source.parse();
                    robusta_formatter::format_compilation_unit(&allocator, &parsed.unit, &options)
                });
            });
        });
    }
    group.finish();
}

fn bench_source_read(criterion: &mut Criterion) {
    let mut group = criterion.benchmark_group("source-read");
    for file in TestFiles::minimal().files() {
        let path = fixtures_dir().join(file.file_name);
        let pool = AllocatorPool::new(1);
        group.bench_function(BenchmarkId::from_parameter(file.file_name), |b| {
            b.iter(|| {
                let allocator = pool.get();
                let source = Source::read_from_file(&path, &allocator);
                source.expect("benchmark fixture should be readable").as_str().is_ok()
            });
        });
    }
    group.finish();
}

fn bench_cli_pipeline(criterion: &mut Criterion) {
    let mut group = criterion.benchmark_group("cli-pipeline");
    for file in TestFiles::minimal().files() {
        let path = fixtures_dir().join(file.file_name);
        let options = Options::default();
        let pool = AllocatorPool::new(1);
        group.bench_function(BenchmarkId::from_parameter(file.file_name), |b| {
            b.iter(|| {
                let allocator = pool.get();
                let source = Source::read_from_file(&path, &allocator);
                let parsed = source.expect("benchmark fixture should be readable").parse();
                robusta_formatter::format_compilation_unit(&allocator, &parsed.unit, &options)
            });
        });
    }
    group.finish();
}

criterion_group!(pipeline, bench_pipeline, bench_source_read, bench_cli_pipeline);
criterion_main!(pipeline);

use robusta_allocator::Allocator;
use robusta_benchmark::{BenchmarkId, Criterion, criterion_group, criterion_main};
use robusta_parser::Source;
use robusta_tasks_common::TestFiles;

fn bench_parser(criterion: &mut Criterion) {
    let mut group = criterion.benchmark_group("parser");
    for file in TestFiles::minimal().files() {
        group.bench_function(BenchmarkId::from_parameter(file.file_name), |b| {
            // Do not include initializing the arena in the benchmark: the
            // product reuses one per worker across files, so do the same here.
            let mut allocator = Allocator::new();
            b.iter_with_setup_wrapper(|runner| {
                allocator.reset();
                // Do not include copying source text into the arena in the benchmark:
                // the product reads a file straight into it.
                let source = Source::from_str(file.source_text, &allocator);
                runner.run(|| source.parse());
            });
        });
    }
    group.finish();
}

criterion_group!(parser, bench_parser);
criterion_main!(parser);

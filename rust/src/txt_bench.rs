//! Opt-in benchmark on a real folder library of `.txt` books (the Otzaria file layout).
//!
//! Env: `OTZ_BENCH_LIB` (library folder), `OTZ_BENCH_INDEX` (index folder, wiped by
//! `index`), `OTZ_BENCH_OUT` (JSON-lines timings), `OTZ_BENCH_RESULTS` (JSON results, for
//! the identity check), `OTZ_BENCH_SAMPLES` (default 5).
//!
//! `cargo test --release --lib txt_bench -- --ignored --nocapture --test-threads=1`

use super::*;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

fn env_path(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name} is not set")))
}

fn samples() -> usize {
    std::env::var("OTZ_BENCH_SAMPLES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(5)
}

fn record(value: serde_json::Value) {
    println!("{value}");
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(env_path("OTZ_BENCH_OUT"))
        .unwrap();
    writeln!(file, "{value}").unwrap();
}

/// Every `.txt` book under `root`, in a stable order.
fn books(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().and_then(|e| e.to_str()) == Some("txt") {
                out.push(path);
            }
        }
    }
    out.sort();
    // OTZ_BENCH_EVERY=n keeps every n-th book: a fixed, reproducible sample of a big library.
    let every = std::env::var("OTZ_BENCH_EVERY")
        .ok()
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(1)
        .max(1);
    out.into_iter().step_by(every).collect()
}

fn topics(root: &Path, book: &Path) -> String {
    let relative = book.strip_prefix(root).unwrap();
    let mut path = String::new();
    for part in relative.parent().unwrap().components() {
        path.push('/');
        path.push_str(&part.as_os_str().to_string_lossy());
    }
    path.push('/');
    path.push_str(&book.file_stem().unwrap().to_string_lossy());
    path
}

#[test]
#[ignore]
fn txt_bench_index() {
    let root = env_path("OTZ_BENCH_LIB");
    let index = env_path("OTZ_BENCH_INDEX");
    let _ = std::fs::remove_dir_all(&index);
    std::fs::create_dir_all(&index).unwrap();
    let books = books(&root);
    let bytes: Vec<Vec<u8>> = books.iter().map(|b| std::fs::read(b).unwrap()).collect();
    let total_bytes: usize = bytes.iter().map(Vec::len).sum();
    let started = Instant::now();
    let mut engine = SearchEngine::new(index.to_str().unwrap());
    let mut docs = 0u64;
    let mut add_ms = 0.0;
    for (book, text) in books.iter().zip(bytes) {
        let t = Instant::now();
        docs += u64::from(
            engine
                .add_text_book_bytes(
                    book.file_stem().unwrap().to_string_lossy().into_owned(),
                    topics(&root, book),
                    book.display().to_string(),
                    text,
                    None,
                    TextStorage::InIndex,
                    None,
                    None,
                )
                .unwrap(),
        );
        add_ms += t.elapsed().as_secs_f64() * 1000.0;
    }
    let commit_started = Instant::now();
    engine.commit().unwrap();
    let commit_ms = commit_started.elapsed().as_secs_f64() * 1000.0;
    let optimize_started = Instant::now();
    engine.optimize().unwrap();
    let optimize_ms = optimize_started.elapsed().as_secs_f64() * 1000.0;
    let total_ms = started.elapsed().as_secs_f64() * 1000.0;
    let index_bytes: u64 = std::fs::read_dir(&index)
        .unwrap()
        .filter_map(|e| e.ok()?.metadata().ok())
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .sum();
    record(serde_json::json!({
        "kind": "index", "books": books.len(), "source_bytes": total_bytes, "docs": docs,
        "add_ms": add_ms, "commit_ms": commit_ms, "optimize_ms": optimize_ms,
        "total_ms": total_ms, "index_bytes": index_bytes,
        "peak_rss_kb": peak_rss_kb(),
    }));
}

fn peak_rss_kb() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    status
        .lines()
        .find(|l| l.starts_with("VmHWM:"))?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
}

fn result_json(result: &SearchResult) -> serde_json::Value {
    serde_json::json!({
        "id": result.id, "file_path": result.file_path, "segment": result.segment,
        "title": result.title, "reference": result.reference, "text": result.text,
        "is_pdf": result.is_pdf,
        "text_status": format!("{:?}", result.text_status),
        "continues_to_next_line": result.continues_to_next_line,
        "merged_count": result.merged_count,
        "merged": result.merged.iter().map(|s| serde_json::json!({
            "id": s.id, "file_path": s.file_path, "segment": s.segment,
            "title": s.title, "reference": s.reference,
        })).collect::<Vec<_>>(),
    })
}

const EXACT: &[&str] = &[
    "שבת",
    "אמר",
    "תורה",
    "משה",
    "ירושלים",
    "קריאת שמע",
    "פיקוח נפש",
    "רמבם",
    "אמר רבי יוחנן",
    "בראשית ברא אלהים",
    "ואהבת לרעך כמוך",
    "תלמוד תורה כנגד כולם",
    "מצות עשה",
    "יום הכפורים",
    "אין עוד מלבדו",
    "זכר לחורבן",
];

const FUZZY: &[&str] = &["שבת", "תפלה", "ירושלים", "קריאת שמע"];

struct Advanced {
    query: &'static str,
    distance: u32,
    scope: SearchScope,
    options: &'static [&'static str],
}

fn advanced() -> Vec<Advanced> {
    let a = |query, distance, scope, options| Advanced {
        query,
        distance,
        scope,
        options,
    };
    vec![
        a("קריאת שמע", 0, SearchScope::WordDistance, &[]),
        a("פיקוח נפש", 3, SearchScope::WordDistance, &[]),
        a("אמר רבי", 5, SearchScope::WordDistance, &[]),
        a("שבת קודש", 0, SearchScope::SameParagraph, &[]),
        a("שבת עירוב", 0, SearchScope::SameSection, &[]),
        a("תורה", 0, SearchScope::WordDistance, &["חלק ממילה"]),
        a("קדש", 0, SearchScope::WordDistance, &["קידומות", "סיומות"]),
        a(
            "קידוש השם",
            0,
            SearchScope::WordDistance,
            &[hebrew_query::OPT_TYPO, "חלק ממילה"],
        ),
    ]
}

fn scope_name(scope: &SearchScope) -> &'static str {
    match scope {
        SearchScope::WordDistance => "WordDistance",
        SearchScope::SameParagraph => "SameParagraph",
        SearchScope::SameSection => "SameSection",
    }
}

fn copy_scope(scope: &SearchScope) -> SearchScope {
    match scope {
        SearchScope::WordDistance => SearchScope::WordDistance,
        SearchScope::SameParagraph => SearchScope::SameParagraph,
        SearchScope::SameSection => SearchScope::SameSection,
    }
}

fn options_of(query: &str, options: &[&str]) -> HashMap<String, HashMap<String, bool>> {
    query
        .split_whitespace()
        .enumerate()
        .map(|(i, word)| {
            let enabled = options.iter().map(|o| (o.to_string(), true));
            (format!("{word}_{i}"), enabled.collect())
        })
        .collect()
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

/// Times `run` cold (caches released before every sample) and returns the median, the
/// first sample's time and the first sample's output.
fn time_cold<T>(engine: &SearchEngine, mut run: impl FnMut() -> T) -> (f64, f64, T) {
    let mut times = Vec::new();
    let mut first = None;
    for _ in 0..samples() {
        engine.release_memory();
        let t = Instant::now();
        let out = run();
        times.push(t.elapsed().as_secs_f64() * 1000.0);
        if first.is_none() {
            first = Some(out);
        }
    }
    let first_ms = times[0];
    (median(times), first_ms, first.unwrap())
}

#[test]
#[ignore]
fn txt_bench_search() {
    let index = env_path("OTZ_BENCH_INDEX");
    let engine = SearchEngine::new(index.to_str().unwrap());
    engine.warm_book_order().unwrap();
    let mut all_results = serde_json::Map::new();
    let mut summary = Vec::new();
    let suite_started = Instant::now();

    for query in EXACT {
        for (order_name, order) in [
            ("catalogue", ResultsOrder::Catalogue),
            ("relevance", ResultsOrder::Relevance),
        ] {
            for (group_name, grouping) in [
                ("flat", None),
                ("section", Some(ResultGrouping::SameSection)),
                ("identical", Some(ResultGrouping::IdenticalText)),
            ] {
                if group_name != "flat" && order_name == "relevance" {
                    continue;
                }
                let (ms, first_ms, out) = time_cold(&engine, || {
                    let mut results = Vec::new();
                    let mut total = None;
                    let mut groups = None;
                    let mut book_counts = None;
                    let mut truncated = false;
                    engine
                        .exact_stream_into(
                            query.to_string(),
                            100,
                            0,
                            order,
                            grouping,
                            50,
                            None,
                            &mut |update| {
                                if update.total_count.is_some() {
                                    total = update.total_count;
                                }
                                if update.group_count.is_some() {
                                    groups = update.group_count;
                                }
                                if update.book_counts.is_some() {
                                    book_counts = update.book_counts;
                                }
                                truncated |= update.truncated;
                                results.extend(update.results);
                                true
                            },
                        )
                        .unwrap();
                    let mut book_counts: Vec<_> =
                        book_counts.unwrap_or_default().into_iter().collect();
                    book_counts.sort();
                    serde_json::json!({
                        "total": total, "groups": groups, "truncated": truncated,
                        "book_counts": book_counts,
                        "results": results.iter().map(result_json).collect::<Vec<_>>(),
                    })
                });
                let key = format!("exact|{query}|{order_name}|{group_name}");
                record(serde_json::json!({"kind": "search", "key": key, "median_ms": ms,
                    "first_ms": first_ms, "total": out["total"]}));
                summary.push(ms);
                all_results.insert(key, out);
            }
        }
    }

    for case in advanced() {
        let (ms, first_ms, out) = time_cold(&engine, || {
            let page = engine
                .search_and_count_advanced(
                    case.query.into(),
                    String::new(),
                    vec![],
                    100,
                    0,
                    case.distance,
                    0,
                    HashMap::new(),
                    HashMap::new(),
                    HashMap::new(),
                    HashMap::new(),
                    options_of(case.query, case.options),
                    HashMap::new(),
                    ResultsOrder::Catalogue,
                    false,
                    false,
                    copy_scope(&case.scope),
                    SearchScope::WordDistance,
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap();
            serde_json::json!({
                "total": page.total_count, "truncated": page.truncated, "groups": page.group_count,
                "results": page.results.iter().map(result_json).collect::<Vec<_>>(),
            })
        });
        let key = format!(
            "advanced|{}|{}|{}|{}",
            case.query,
            case.distance,
            scope_name(&case.scope),
            case.options.join("+")
        );
        record(serde_json::json!({"kind": "search", "key": key, "median_ms": ms,
            "first_ms": first_ms, "total": out["total"]}));
        summary.push(ms);
        all_results.insert(key, out);
    }

    for query in FUZZY {
        let (ms, first_ms, out) = time_cold(&engine, || {
            let page = engine
                .search_and_count_fuzzy(
                    query.to_string(),
                    vec![],
                    100,
                    0,
                    1,
                    ResultsOrder::Catalogue,
                    false,
                    false,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap();
            serde_json::json!({
                "total": page.total_count, "truncated": page.truncated,
                "results": page.results.iter().map(result_json).collect::<Vec<_>>(),
            })
        });
        let key = format!("fuzzy|{query}");
        record(serde_json::json!({"kind": "search", "key": key, "median_ms": ms,
            "first_ms": first_ms, "total": out["total"]}));
        summary.push(ms);
        all_results.insert(key, out);
    }

    record(serde_json::json!({
        "kind": "search_summary", "cases": summary.len(),
        "sum_of_medians_ms": summary.iter().sum::<f64>(),
        "suite_ms": suite_started.elapsed().as_secs_f64() * 1000.0,
    }));
    std::fs::write(
        env_path("OTZ_BENCH_RESULTS"),
        serde_json::to_string_pretty(&serde_json::Value::Object(all_results)).unwrap(),
    )
    .unwrap();
}

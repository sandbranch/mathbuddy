//! Model evaluation: a real model in the real assistant loop, against a real
//! Python kernel and a real R with the bridge, on tasks with known answers.
//! Off by default (it needs a model); run it on the machine you mean to use:
//!
//!   MATHBUDDY_EVAL_LLAMACPP=127.0.0.1:8093=minicpm5-15b \
//!   MATHBUDDY_EVAL_MODEL=minicpm5-15b [MATHBUDDY_EVAL_THINK=1] [MATHBUDDY_EVAL_REPS=3] \
//!   cargo test --test model_eval -- --ignored --nocapture
//!
//! Every run the model asks for is approved. A task passes only on the right
//! numbers: in the answer, in a variable it made, or in the chart it drew
//! (read back from ggplot_build, so a wrong chart with confident words fails).

mod common;

use std::{
    sync::{Arc, atomic::AtomicBool},
    time::Instant,
};

use common::*;
use mathbuddy::{
    assistant::Assistant, kernel::KernelWatch, llm::Server, rbridge::RBridge, session::Connection,
};
use tokio::sync::mpsc;

/// Every number in a text, "1.2e-06" and "68.81" included.
fn numbers(text: &str) -> Vec<f64> {
    let mut out = Vec::new();
    // "6.66 × 10⁻⁶", "6.66 x 10^-6" and "6.66·10⁻⁶" as 6.66e-6
    let sup = |c: char| match c {
        '⁰' => Some('0'),
        '¹' => Some('1'),
        '²' => Some('2'),
        '³' => Some('3'),
        '⁴' => Some('4'),
        '⁵' => Some('5'),
        '⁶' => Some('6'),
        '⁷' => Some('7'),
        '⁸' => Some('8'),
        '⁹' => Some('9'),
        '⁻' => Some('-'),
        _ => None,
    };
    let mut plain = String::new();
    for c in text.chars() {
        plain.push(sup(c).unwrap_or(c));
    }
    let mut cleaned = plain.replace(['\u{2212}', '\u{2013}'], "-").replace(',', "");
    for times in [
        " × 10^", " × 10", "×10^", "×10", " x 10^", "·10^", "·10", "*10^",
    ] {
        cleaned = cleaned.replace(times, "e");
    }
    let mut cur = String::new();
    let flush = |cur: &mut String, out: &mut Vec<f64>| {
        let t = cur.trim_end_matches(['e', 'E', '-', '+', '.']);
        if let Ok(v) = t.parse::<f64>() {
            out.push(v);
        }
        cur.clear();
    };
    let chars: Vec<char> = cleaned.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        let prev = if i > 0 { chars[i - 1] } else { ' ' };
        let ok = c.is_ascii_digit()
            || (c == '.' && !cur.is_empty())
            || (c == '-' && cur.is_empty() && !prev.is_ascii_alphanumeric())
            || ((c == 'e' || c == 'E') && !cur.is_empty() && !cur.contains(['e', 'E']))
            || ((c == '-' || c == '+') && cur.ends_with(['e', 'E']));
        if ok {
            cur.push(c);
        } else if !cur.is_empty() {
            flush(&mut cur, &mut out);
        }
    }
    if !cur.is_empty() {
        flush(&mut cur, &mut out);
    }
    out
}

fn has(text: &str, want: f64, rel: f64) -> bool {
    numbers(text)
        .iter()
        .any(|v| (v - want).abs() <= rel * want.abs().max(1e-12))
}

struct Outcome {
    task: &'static str,
    ok: bool,
    secs: f64,
    runs: usize,
    note: String,
    /// the code it ran, shown when the task fails
    code: Vec<String>,
}

async fn ask(server: &Server, conn: &Connection, q: &str) -> (String, Vec<String>, f64) {
    let mut a = Assistant::default();
    let (etx, _erx) = mpsc::unbounded_channel();
    let t0 = Instant::now();
    let answer = a
        .ask(
            server,
            Some(conn),
            q,
            etx,
            Box::new(|_c: String| Box::pin(async { true })),
            Arc::new(AtomicBool::new(false)),
        )
        .await
        .unwrap_or_else(|e| format!("(error: {e:#})"));
    (answer, a.runs.clone(), t0.elapsed().as_secs_f64())
}

fn short(s: &str) -> String {
    let one = s.replace('\n', " ");
    one.chars().take(160).collect()
}

async fn python_tasks(server: &Server, out: &mut Vec<Outcome>) {
    let k = python_kernel().await;
    let mut fe = Frontend::new(&k.info).await;
    fe.run(
        "import numpy as np, pandas as pd\n\
         T = np.array([300, 310, 320, 330, 340, 350.0])\n\
         rates = pd.DataFrame({'T_K': T, 'k_per_s': 1.2e9 * np.exp(-68810 / (8.314 * T))})\n\
         df = pd.DataFrame({'g': ['A', 'B', 'C'] * 4, 'y': [4.2, 5.1, 3.9, 5.6, 4.4, 5.0, 4.8, 4.6, 3.3, 5.0, 4.0, 4.7]})\n\
         x = np.arange(10.0)\n\
         y = 3.7 * x + 1.2",
    )
    .await;
    let (tx, _rx) = mpsc::unbounded_channel();
    let conn = Connection::Kernel(KernelWatch::connect(&k.cf, tx).await.unwrap());

    let (a, runs, secs) = ask(
        server,
        &conn,
        "Fit an Arrhenius equation to the data in rates. What is the activation energy in kJ/mol?",
    )
    .await;
    out.push(Outcome {
        task: "py arrhenius Ea",
        ok: has(&a, 68.81, 0.005),
        secs,
        runs: runs.len(),
        code: runs.clone(),
        note: short(&a),
    });

    // means: A 4.9, B 4.525, C 4.225
    let (a, runs, secs) = ask(
        server,
        &conn,
        "What is the mean of y for each group g in df?",
    )
    .await;
    out.push(Outcome {
        task: "py group means",
        ok: has(&a, 4.9, 0.002) && has(&a, 4.525, 0.002) && has(&a, 4.225, 0.002),
        secs,
        runs: runs.len(),
        code: runs.clone(),
        note: short(&a),
    });

    let (a, runs, secs) = ask(
        server,
        &conn,
        "Turn this pasted table into a pandas DataFrame called tbl:\n\
         sample  Tg_C  density\nPLA  60.5  1.24\nPHB  4.0  1.25\nPBS  -32  1.26",
    )
    .await;
    let made = conn.inspect("tbl").await.unwrap_or_default();
    out.push(Outcome {
        task: "py paste table",
        ok: made.contains("PBS") && made.contains("-32") && made.contains("1.26"),
        secs,
        runs: runs.len(),
        code: runs.clone(),
        note: format!("tbl: {}", short(&made)),
    });
    let _ = a;

    let (a, runs, secs) = ask(
        server,
        &conn,
        "Fit a straight line to y against x (the arrays x and y). What are the slope and intercept?",
    )
    .await;
    out.push(Outcome {
        task: "py line fit",
        ok: has(&a, 3.7, 0.001) && has(&a, 1.2, 0.001),
        secs,
        runs: runs.len(),
        code: runs.clone(),
        note: short(&a),
    });
}

async fn r_tasks(server: &Server, out: &mut Vec<Outcome>) {
    let bridge = std::env::temp_dir().join(format!("mathbuddy-eval-{}.R", uuid::Uuid::new_v4()));
    std::fs::write(&bridge, mathbuddy::rbridge::BRIDGE_R).unwrap();
    let mut r = RSession::start(&bridge);
    r.send("suppressMessages(library(ggplot2))");
    r.send(
        "d <- data.frame(g = rep(c('ctrl', 'treat'), each = 8), \
         y = c(9.8, 10.4, 10.1, 9.6, 10.9, 10.2, 9.7, 10.3, 11.2, 11.9, 11.4, 12.1, 11.0, 11.6, 11.8, 11.3))",
    );
    let reg = r.registry().await;
    let (tx, _rx) = mpsc::unbounded_channel();
    let b = RBridge::connect(&reg, tx).await.unwrap();
    let (_, p) = b
        .run("cat(signif(t.test(y ~ g, data = d)$p.value, 6))")
        .await
        .unwrap();
    let p: f64 = p.trim().parse().unwrap();
    let conn = Connection::R(b);

    let (a, runs, secs) = ask(
        server,
        &conn,
        "Is there a significant difference in y between the groups in d? Give the p-value of a t-test.",
    )
    .await;
    out.push(Outcome {
        task: "r t-test p",
        ok: has(&a, p, 0.05),
        secs,
        runs: runs.len(),
        code: runs.clone(),
        note: format!("p = {p}: {}", short(&a)),
    });

    let (a, runs, secs) = ask(
        server,
        &conn,
        "Make a bar chart with ggplot2 of the mean of y for each group in d.",
    )
    .await;
    let Connection::R(b) = &conn else {
        unreachable!()
    };
    let drawn = b
        .run("bd <- ggplot2::ggplot_build(ggplot2::last_plot())$data[[1]]; cat(sort(round(bd$y, 3)))")
        .await
        .map(|(_, o)| o)
        .unwrap_or_default();
    let bars = numbers(&drawn);
    out.push(Outcome {
        task: "r bar chart of means",
        ok: bars.len() == 2
            && (bars[0] - 10.125).abs() < 0.002
            && (bars[1] - 11.5375).abs() < 0.002,
        secs,
        runs: runs.len(),
        code: runs.clone(),
        note: format!("bars {}", drawn.trim()),
    });
    // what it says about the chart: any means it states must be the real ones
    let stated: Vec<f64> = numbers(&a)
        .into_iter()
        .filter(|v| (9.0..13.0).contains(v))
        .collect();
    out.push(Outcome {
        task: "r chart words",
        ok: stated
            .iter()
            .all(|v| (v - 10.125).abs() <= 0.051 || (v - 11.5375).abs() <= 0.051),
        secs: 0.0,
        runs: 0,
        code: Vec::new(),
        note: short(&a),
    });
    let _ = std::fs::remove_file(&bridge);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a model: see the top of this file"]
async fn model_eval() {
    let host = std::env::var("MATHBUDDY_EVAL_LLAMACPP").expect("MATHBUDDY_EVAL_LLAMACPP");
    let model = std::env::var("MATHBUDDY_EVAL_MODEL").expect("MATHBUDDY_EVAL_MODEL");
    let think = std::env::var("MATHBUDDY_EVAL_THINK").is_ok_and(|v| v == "1");
    let reps: usize = std::env::var("MATHBUDDY_EVAL_REPS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3);
    let mut server = Server::llamacpp(&host, think);
    server.model = model.clone();

    let mut all = Vec::new();
    for rep in 1..=reps {
        let mut out = Vec::new();
        python_tasks(&server, &mut out).await;
        r_tasks(&server, &mut out).await;
        for o in &out {
            println!(
                "rep {rep} {:22} {:4} {:6.1} s {} run(s)  {}",
                o.task,
                if o.ok { "PASS" } else { "FAIL" },
                o.secs,
                o.runs,
                o.note
            );
        }
        for o in out.iter().filter(|o| !o.ok) {
            for c in &o.code {
                println!("    ran ({}): {}", o.task, c.replace('\n', " ⏎ "));
            }
        }
        all.extend(out);
    }
    let pass = all.iter().filter(|o| o.ok).count();
    let secs: f64 = all.iter().map(|o| o.secs).sum();
    println!(
        "\n{model} (thinking {}): {pass} of {} passed, {:.0} s in all, {:.1} s a question",
        if think { "on" } else { "off" },
        all.len(),
        secs,
        secs / all.iter().filter(|o| o.secs > 0.0).count() as f64
    );
}

#[test]
fn numbers_reads_answers() {
    assert_eq!(numbers("Ea = 68.81 kJ/mol"), vec![68.81]);
    assert_eq!(numbers("p = 1.2e-06, t-test"), vec![1.2e-06]);
    assert_eq!(
        numbers("A: 4.7, B: 4.35; slope −3.5"),
        vec![4.7, 4.35, -3.5]
    );
    assert_eq!(numbers("PLA-1 at 60 C."), vec![1.0, 60.0]);
    assert!(has("intercept 1.2000", 1.2, 0.001));
    assert!(has("p ≈ 6.66 × 10⁻⁶ (Welch)", 6.66367e-6, 0.05));
    assert!(has("p = 6.66 x 10^-6", 6.66367e-6, 0.05));
    assert!(has("p-value: 6.664e-06", 6.66367e-6, 0.05));
}

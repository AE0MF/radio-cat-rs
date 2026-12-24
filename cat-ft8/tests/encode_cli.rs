// Copyright 2026 Matt Franklin
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! The `cat-ft8-encode` command: its arguments, exit status and output
//! file.

#![cfg(feature = "std")]

use std::fs::File;
use std::io::BufReader;
use std::path::PathBuf;
use std::process::{Command, Output};

use cat_ft8::{wav, SAMPLE_RATE, SLOT_SAMPLES};

/// A file in the temporary directory, unique to this process and `name`.
fn temp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("cat-ft8-encode-{}-{name}", std::process::id()))
}

fn encode_cmd(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cat-ft8-encode"))
        .args(args)
        .output()
        .unwrap()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn writes_a_slot_and_prints_the_symbols() {
    let path = temp("ok.wav");
    let out = encode_cmd(&[
        "CQ K1ABC FN42",
        "--dt",
        "0.3",
        "--out",
        path.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let text = String::from_utf8(out.stdout).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "type 1");
    assert_eq!(lines[1].len(), "bits77 ".len() + 77);
    assert_eq!(lines[2].len(), "symbols ".len() + 79);
    let w = wav::read_wav(BufReader::new(File::open(&path).unwrap())).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!((w.sample_rate, w.channels), (SAMPLE_RATE, 1));
    assert_eq!(w.samples.len(), SLOT_SAMPLES);
    // Silent before 0.8 s, sounding just after.
    let at = |s: f32| (s * SAMPLE_RATE as f32) as usize;
    assert!(w.samples[..at(0.79)].iter().all(|&x| x == 0));
    assert!(w.samples[at(0.85)..at(0.9)].iter().any(|&x| x != 0));
}

#[test]
fn help_succeeds_on_stdout() {
    for flag in ["--help", "-h"] {
        let out = encode_cmd(&[flag]);
        assert_eq!(out.status.code(), Some(0));
        assert!(String::from_utf8_lossy(&out.stdout).starts_with("usage: cat-ft8-encode"));
    }
}

#[test]
fn usage_errors_exit_with_2() {
    let path = temp("never.wav");
    let p = path.to_str().unwrap();
    for (args, says) in [
        (&[][..], "usage:"),
        (&["CQ K1ABC FN42"][..], "usage:"),
        (&["--out", p][..], "usage:"),
        (&["CQ K1ABC FN42", "--out"][..], "--out needs a value"),
        (
            &["CQ K1ABC FN42", "--out", p, "--bogus"][..],
            "unknown option --bogus",
        ),
        (
            &["CQ K1ABC FN42", "extra", "--out", p][..],
            "unexpected argument extra",
        ),
        (&["CQ K1ABC FN42", "--dt", "x", "--out", p][..], "--dt:"),
        (&["CQ K1ABC FN42", "--freq", "x", "--out", p][..], "--freq:"),
        (&["CQ K1ABC FN42", "--dt", "NaN", "--out", p][..], "--dt:"),
        (&["CQ K1ABC FN42", "--dt", "inf", "--out", p][..], "--dt:"),
        // Starts at or after the slot's end, or ends at or before its start.
        (
            &["CQ K1ABC FN42", "--dt", "14.5", "--out", p][..],
            "outside",
        ),
        (
            &["CQ K1ABC FN42", "--dt", "1e30", "--out", p][..],
            "outside",
        ),
        (
            &["CQ K1ABC FN42", "--dt", "-13.14", "--out", p][..],
            "outside",
        ),
        (
            &["CQ K1ABC FN42", "--dt", "-1e30", "--out", p][..],
            "outside",
        ),
    ] {
        let out = encode_cmd(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {}", stderr(&out));
        assert!(stderr(&out).contains(says), "{args:?}: {}", stderr(&out));
    }
    assert!(!path.exists());
}

#[test]
fn a_transmission_partly_inside_the_slot_is_written() {
    // 12.64 s long from 0.5 + dt: a sample inside at either end.
    for dt in ["14.49", "-13.12"] {
        let path = temp(&format!("edge{dt}.wav"));
        let out = encode_cmd(&["CQ K1ABC FN42", "--dt", dt, "--out", path.to_str().unwrap()]);
        assert_eq!(out.status.code(), Some(0), "{dt}: {}", stderr(&out));
        let w = wav::read_wav(BufReader::new(File::open(&path).unwrap())).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(w.samples.iter().any(|&x| x != 0), "{dt}");
    }
}

#[test]
fn run_errors_exit_with_1() {
    let path = temp("bad.wav");
    let out = encode_cmd(&[
        "CQ K1ABC FN42 +99 EXTRA WORDS HERE",
        "--out",
        path.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    let dir =
        std::env::temp_dir().join(format!("cat-ft8-encode-{}-no-such-dir", std::process::id()));
    let out = encode_cmd(&[
        "CQ K1ABC FN42",
        "--out",
        dir.join("x.wav").to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(stderr(&out).contains("x.wav"));
}

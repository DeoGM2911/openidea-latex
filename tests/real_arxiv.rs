//! Asks arXiv with the installed `curl`: `cargo test --test real_arxiv -- --ignored`.

use openidea_latex::arxiv::{entry, find, number};

#[test]
#[ignore = "needs the network"]
fn arxiv_still_answers_in_the_same_form() {
    for (input, doi) in [("https://arxiv.org/abs/1706.03762v5", None), ("hep-th/9711200", Some("{10.1023/"))] {
        let number = number(input).unwrap();
        let url = format!("https://arxiv.org/bibtex/{number}");
        let run = std::process::Command::new("curl").args(["-sf", "-m", "10", &url]).output().unwrap();
        let added = entry(&String::from_utf8(run.stdout).unwrap(), &number, "").expect("a reference");
        assert!(find(&added, &number).is_some());
        assert!(doi.is_none_or(|doi| added.contains(doi)), "{added}");
    }
    let url = "https://arxiv.org/bibtex/9912.99999";
    let run = std::process::Command::new("curl")
        .args(["-s", "-m", "10", "-o", "-", "-w", "%{http_code}", url])
        .output()
        .unwrap();
    let answer = String::from_utf8(run.stdout).unwrap();
    assert!(answer.ends_with("400") || answer.ends_with("404"), "{answer}");
}

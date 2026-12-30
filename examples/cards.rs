//! Prints cards as the plugin makes them, one JSON object on each line. `web-src/katex.test.js` draws them.

use openidea_latex::commands;
use openidea_latex::math::{card, formula_at};
use openidea_latex::target::Files;
use serde_json::json;

const PREAMBLE: &str = r"
\newcommand{\R}{\mathbb{R}}
\newcommand{\norm}[2][2]{\left\|#2\right\|_{#1}}
\newcommand{\set}[1]{\{#1\}}
\renewcommand{\phi}{\varphi}
\let\epsilon\varepsilon
\let\oldpsi\psi \renewcommand{\psi}{\oldpsi_0}
\DeclareMathOperator{\rank}{rank}
\DeclareMathOperator*{\argmin}{arg\,min}
\DeclarePairedDelimiter{\abs}{\lvert}{\rvert}
\def\pair<#1,#2>{\langle#1,#2\rangle}
\newcommand{\eps}{\ensuremath{\varepsilon}\xspace}
\newcommand{\be}{\begin{equation}}
\newcommand{\ee}{\end{equation}}
\newenvironment{eq}[1]{\begin{equation}\label{#1}}{\end{equation}}
\newcommand{\alignedeq}[1]{\begin{align}#1\end{align}}
\newcommand{\bmat}{\begin{bmatrix}}
\newcommand{\emat}{\end{bmatrix}}
\newcommand{\loop}{\loop}
\newcommand{\grow}{\grow\grow}
";

/// Each formula, and the text it is drawn as; none when it has to be shown as an error.
const FORMULAS: [(&str, Option<&str>); 50] = [
    (r"$a+b$", Some("a+b")),
    (r"\(a\)", Some("a")),
    (r"$$a$$", Some("a")),
    (r"\[a\]", Some("a")),
    (r"\begin{math}a\end{math}", Some("a")),
    (r"\begin{displaymath}a\end{displaymath}", Some("a")),
    (r"\begin{equation}\label{eq:a_1&}a=b\end{equation}", Some("a=b")),
    (r"\begin{equation}\begin{split}a&=b\\&=c\end{split}\end{equation}", Some("a=b=c")),
    (r"\begin{align}a&=b\label{x}\\c&=d\nonumber\end{align}", Some("ac=b=d")),
    (r"\begin{align*}a&=b & c&=d\\ \end{align*}", Some("a=bc=d")),
    (r"\begin{gather}a\\b\end{gather}", Some("ab")),
    (r"\begin{multline}\shoveleft{a}\\b\\ \shoveright{c}\end{multline}", Some("abc")),
    (r"\begin{eqnarray}a&=&b\\&=&c\end{eqnarray}", Some("a=b=c")),
    (r"\begin{eqnarray*}\lefteqn{a}\\&=&c\end{eqnarray*}", Some("a=c")),
    (r"\begin{flalign}a&=b\end{flalign}", Some("a=b")),
    (r"\begin{alignat}{2}a&=b&\quad c&=d\end{alignat}", Some("a=bc=d")),
    (r"\begin{align}a&=b\\ \intertext{and if $x$}c&=d\end{align}", Some("aandifxc=b=d")),
    (r"\begin{align}a&=b\\ \shortintertext{so}c&=d\end{align}", Some("asoc=b=d")),
    ("\\begin{align}\r\n  a &= b \\\\% c\r\n%  x &= y \\\\\r\n  c &= 5\\% \r\n\\end{align}", Some("ac=b=5%")),
    (r"$x\in\R$", Some("x∈R")),
    (r"$\norm{x}+\norm[p]{y}$", Some("∥x∥2+∥y∥p")),
    (r"$\set{x}$", Some("{x}")),
    (r"$\phi\epsilon$", Some("φε")),
    (r"$\psi$", Some("ψ0")),
    (r"$\rank A$", Some("rankA")),
    (r"$$\argmin_x f$$", Some("xargminf")),
    // The bars of a larger size are pictures.
    (r"$\abs{x}\abs*{y}\abs[\big]{z}$", Some("∣x∣∣y∣z")),
    (r"$\pair<a,b>$", Some("⟨a,b⟩")),
    (r"$\eps^2$", Some("ε2")),
    (r"$\mathbbm{1}\mathds{R}$", Some("1R")),
    (r"$a \text{ by \ref{eq:a_1}}\eqref{b}$", Some("abyeq:a_1(b)")),
    (r"\[a\tag{1}\]", Some("a(1)")),
    (r"\begin{equation}a\tag{\ref{x}}\end{equation}", Some("a(x)")),
    (r"$\text{ß, đ}$", Some("ß,đ")),
    (r"$\text{if $x>0$}$", Some("ifx>0")),
    (r"$\begin{cases}1&a\\2&b\end{cases}$", Some("{12ab")),
    (r"$\vspace{1em}a\displaybreak$", Some("a")),
    (r"$\bm{x}\boldsymbol{y}\mathcal{L}$", Some("xyL")),
    (r"$x_{\mbox{e-p}}\mbox{ if $x$}$", Some("xe-pifx")),
    (r"$\sqrt[\leftroot{-2}\uproot{2}n]{k}$", Some("nk")),
    (r"\be a=b \label{x} \ee", Some("a=b")),
    (r"\begin{eq}{eq:x_1}a=b\end{eq}", Some("a=b")),
    (r"\alignedeq{a&=b\\c&=d}", Some("ac=b=d")),
    (r"\be\bmat a & b \emat\ee", Some("[ab]")),
    (r"$\unknown{x}$", None),
    (r"$\frac{a$", None),
    (r"$\loop$", None),
    (r"$\grow$", None),
    (r"$a^b^c$", None),
    (r"\begin{align}a&=b\end{align}", Some("a=b")),
];

struct Document;

impl Files for Document {
    fn read(&self, path: &str) -> Option<String> {
        (path == "/p/a.tex").then(|| PREAMBLE.to_owned())
    }

    fn tex_files(&self, _: &str) -> Vec<String> {
        Vec::new()
    }
}

fn main() {
    let commands = commands::read("/p/a.tex", &Document);
    for (source, drawn) in FORMULAS {
        let formula = formula_at(source, 1, &commands).expect(source);
        println!("{}", json!({"source": source, "drawn": drawn, "card": card(&formula, &commands)}));
    }
}

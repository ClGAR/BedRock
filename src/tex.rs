//! Reads formulas written like in LaTeX and writes them as text or for web pages.

pub type Nodes = Vec<Node>;

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    /// Letters are variables and stand in italics.
    Letter(String),
    /// Digits, signs and names of functions.
    Sign(String),
    /// A sign with its limits above and below, like a sum.
    Big(String),
    Fraction(Nodes, Nodes),
    Root(Nodes, Nodes),
    Script { base: Box<Node>, above: Nodes, below: Nodes },
    /// Brackets that are as high as what is in them.
    Fence(String, Nodes, String),
    Grid(Vec<Vec<Nodes>>),
}

/// Formulas nested deeper than this are cut off.
const MAX_DEPTH: usize = 24;

const SIGNS: &[(&str, &str)] = &[
    ("alpha", "α"), ("beta", "β"), ("gamma", "γ"), ("delta", "δ"), ("epsilon", "ϵ"), ("varepsilon", "ε"),
    ("zeta", "ζ"), ("eta", "η"), ("theta", "θ"), ("vartheta", "ϑ"), ("iota", "ι"), ("kappa", "κ"),
    ("lambda", "λ"), ("mu", "μ"), ("nu", "ν"), ("xi", "ξ"), ("pi", "π"), ("rho", "ρ"), ("sigma", "σ"),
    ("tau", "τ"), ("upsilon", "υ"), ("phi", "ϕ"), ("varphi", "φ"), ("chi", "χ"), ("psi", "ψ"), ("omega", "ω"),
    ("Gamma", "Γ"), ("Delta", "Δ"), ("Theta", "Θ"), ("Lambda", "Λ"), ("Xi", "Ξ"), ("Pi", "Π"), ("Sigma", "Σ"),
    ("Phi", "Φ"), ("Psi", "Ψ"), ("Omega", "Ω"), ("times", " × "), ("cdot", " · "), ("div", " ÷ "),
    ("pm", " ± "), ("mp", " ∓ "), ("leq", " ≤ "), ("le", " ≤ "), ("geq", " ≥ "), ("ge", " ≥ "),
    ("neq", " ≠ "), ("ne", " ≠ "), ("approx", " ≈ "), ("equiv", " ≡ "), ("sim", " ∼ "), ("propto", " ∝ "),
    ("ll", " ≪ "), ("gg", " ≫ "), ("infty", "∞"), ("partial", "∂"), ("nabla", "∇"), ("forall", "∀"),
    ("exists", "∃"), ("in", " ∈ "), ("notin", " ∉ "), ("subset", " ⊂ "), ("subseteq", " ⊆ "),
    ("supset", " ⊃ "), ("cup", " ∪ "), ("cap", " ∩ "), ("emptyset", "∅"), ("varnothing", "∅"),
    ("land", " ∧ "), ("lor", " ∨ "), ("neg", "¬"), ("oplus", " ⊕ "), ("otimes", " ⊗ "), ("circ", "∘"),
    ("bullet", "•"), ("star", "⋆"), ("to", " → "), ("rightarrow", " → "), ("leftarrow", " ← "),
    ("Rightarrow", " ⇒ "), ("Leftarrow", " ⇐ "), ("implies", " ⟹ "), ("iff", " ⟺ "),
    ("leftrightarrow", " ↔ "), ("Leftrightarrow", " ⇔ "), ("mapsto", " ↦ "), ("ldots", "…"), ("dots", "…"),
    ("cdots", "⋯"), ("vdots", "⋮"), ("ddots", "⋱"), ("angle", "∠"), ("perp", " ⊥ "), ("parallel", " ∥ "),
    ("mid", " ∣ "), ("langle", "⟨"), ("rangle", "⟩"), ("lfloor", "⌊"), ("rfloor", "⌋"), ("lceil", "⌈"),
    ("rceil", "⌉"), ("hbar", "ℏ"), ("ell", "ℓ"), ("Re", "ℜ"), ("Im", "ℑ"), ("degree", "°"), ("prime", "′"),
    ("quad", "  "), ("qquad", "    "), (",", " "), (";", " "), (":", " "), ("!", ""), (" ", " "), ("{", "{"),
    ("}", "}"), ("%", "%"), ("$", "$"), ("&", "&"), ("#", "#"), ("_", "_"), ("|", "‖"), ("lbrace", "{"),
    ("rbrace", "}"), ("therefore", "∴ "), ("because", "∵ "), ("checkmark", "✓"), ("displaystyle", ""),
    ("limits", ""), ("nolimits", ""), ("textstyle", ""),
];

const BIG: &[(&str, &str)] = &[
    ("sum", "∑"), ("prod", "∏"), ("int", "∫"), ("iint", "∬"), ("oint", "∮"), ("bigcup", "⋃"), ("bigcap", "⋂"),
    ("lim", "lim"), ("max", "max"), ("min", "min"), ("sup", "sup"), ("inf", "inf"),
];

const FUNCTIONS: [&str; 18] = [
    "sin", "cos", "tan", "cot", "sec", "csc", "arcsin", "arccos", "arctan", "sinh", "cosh", "tanh", "log", "ln",
    "exp", "det", "gcd", "arg",
];

const ACCENTS: [(&str, char); 8] = [
    ("vec", '\u{20D7}'), ("hat", '\u{0302}'), ("bar", '\u{0304}'), ("overline", '\u{0305}'),
    ("tilde", '\u{0303}'), ("dot", '\u{0307}'), ("ddot", '\u{0308}'), ("underline", '\u{0332}'),
];

struct Reader<'a> {
    rest: &'a str,
    depth: usize,
}

impl<'a> Reader<'a> {
    fn next(&mut self) -> Option<char> {
        let c = self.rest.chars().next()?;
        self.rest = &self.rest[c.len_utf8()..];
        Some(c)
    }

    fn take(&mut self, start: &str) -> bool {
        let rest = self.rest.strip_prefix(start);
        self.rest = rest.unwrap_or(self.rest);
        rest.is_some()
    }

    /// The name after a backslash: letters, or one sign.
    fn command(&mut self) -> &'a str {
        let letters = self.rest.bytes().take_while(u8::is_ascii_alphabetic).count();
        let length = if letters > 0 { letters } else { self.rest.chars().next().map_or(0, char::len_utf8) };
        let (name, rest) = self.rest.split_at(length);
        self.rest = rest;
        name
    }

    /// The text of `{...}` as it is written.
    fn raw_group(&mut self) -> &'a str {
        self.rest = self.rest.trim_start();
        if !self.take("{") {
            return "";
        }
        let end = self.rest.find('}').unwrap_or(self.rest.len());
        let text = &self.rest[..end];
        self.rest = self.rest[end..].strip_prefix('}').unwrap_or("");
        text
    }

    /// `{...}` or the one sign that stands for it.
    fn group(&mut self) -> Nodes {
        self.rest = self.rest.trim_start();
        if self.take("{") {
            let nodes = self.nodes(&["}"]);
            self.take("}");
            nodes
        } else {
            self.node().into_iter().collect()
        }
    }

    /// Everything up to one of the ends, which stays.
    fn nodes(&mut self, ends: &[&str]) -> Nodes {
        let mut nodes = Nodes::new();
        self.depth += 1;
        while !self.rest.is_empty() && !ends.iter().any(|end| self.rest.starts_with(end)) {
            if self.depth > MAX_DEPTH {
                self.rest = "";
                break;
            }
            let is_above = self.rest.starts_with(['^', '\'']);
            if !is_above && !self.rest.starts_with('_') {
                nodes.extend(self.node());
                continue;
            }
            let first = self.next();
            let script = if first == Some('\'') { vec![Node::Sign("′".into())] } else { self.group() };
            let base = nodes.pop().unwrap_or(Node::Sign(String::new()));
            let (base, mut above, mut below) = match base {
                Node::Script { base, above, below } => (base, above, below),
                base => (Box::new(base), Nodes::new(), Nodes::new()),
            };
            if is_above { above.extend(script) } else { below.extend(script) }
            nodes.push(Node::Script { base, above, below });
        }
        self.depth -= 1;
        nodes
    }

    fn node(&mut self) -> Option<Node> {
        let c = self.next()?;
        Some(match c {
            '\\' => return self.named(),
            '{' => {
                let nodes = self.nodes(&["}"]);
                self.take("}");
                Node::Fence(String::new(), nodes, String::new())
            }
            '}' | '&' => return None,
            '~' => Node::Sign(" ".into()),
            c if c.is_whitespace() => return None,
            '-' => Node::Sign(" − ".into()),
            '*' => Node::Sign("∗".into()),
            '+' | '=' | '<' | '>' => Node::Sign(format!(" {c} ")),
            ',' => Node::Sign(", ".into()),
            c if c.is_alphabetic() => Node::Letter(c.into()),
            c => Node::Sign(c.into()),
        })
    }

    fn named(&mut self) -> Option<Node> {
        let name = self.command();
        let find = |list: &[(&str, &'static str)]| list.iter().find(|(known, _)| *known == name).map(|(_, sign)| *sign);
        Some(match name {
            "frac" | "dfrac" | "tfrac" => Node::Fraction(self.group(), self.group()),
            "binom" => {
                let grid = vec![vec![self.group()], vec![self.group()]];
                Node::Fence("(".into(), vec![Node::Grid(grid)], ")".into())
            }
            "sqrt" => {
                let mut index = Nodes::new();
                if self.take("[") {
                    index = self.nodes(&["]"]);
                    self.take("]");
                }
                Node::Root(index, self.group())
            }
            "text" | "mathrm" | "textbf" | "mathbf" | "operatorname" | "mathbb" | "mathcal" | "textit" => {
                Node::Sign(self.raw_group().to_string())
            }
            "left" => {
                let open = self.fence();
                let nodes = self.nodes(&["\\right"]);
                let close = if self.take("\\right") { self.fence() } else { String::new() };
                Node::Fence(open, nodes, close)
            }
            "begin" => self.grid(),
            "end" => {
                self.raw_group();
                return None;
            }
            "right" | "\\" => return None,
            _ if FUNCTIONS.contains(&name) => Node::Sign(format!("{name} ")),
            _ => {
                if let Some((_, mark)) = ACCENTS.iter().find(|(known, _)| *known == name) {
                    let inside = plain(&self.group());
                    Node::Letter(inside.chars().flat_map(|c| [c, *mark]).collect())
                } else if let Some(sign) = find(BIG) {
                    Node::Big(sign.into())
                } else {
                    Node::Sign(find(SIGNS).map_or_else(|| name.to_string(), ToString::to_string))
                }
            }
        })
    }

    fn fence(&mut self) -> String {
        match self.next() {
            Some('.') | None => String::new(),
            Some('\\') => match self.command() {
                "langle" => "⟨".into(),
                "rangle" => "⟩".into(),
                "|" => "‖".into(),
                name => name.trim_matches(char::is_alphabetic).to_string(),
            },
            Some(c) => c.into(),
        }
    }

    /// `\begin{...}` to `\end{...}`: rows and columns.
    fn grid(&mut self) -> Node {
        let kind = self.raw_group();
        if kind == "array" {
            self.raw_group();
        }
        let mut rows = vec![Vec::new()];
        loop {
            let cell = self.nodes(&["&", "\\\\", "\\end"]);
            if let Some(row) = rows.last_mut() {
                row.push(cell);
            }
            if self.take("\\\\") {
                rows.push(Vec::new());
            } else if !self.take("&") {
                break;
            }
        }
        if self.take("\\end") {
            self.raw_group();
        }
        rows.retain(|row| row.iter().any(|cell| !cell.is_empty()));
        let (open, close) = match kind {
            "pmatrix" => ("(", ")"),
            "bmatrix" => ("[", "]"),
            "vmatrix" => ("|", "|"),
            "cases" => ("{", ""),
            _ => ("", ""),
        };
        Node::Fence(open.into(), vec![Node::Grid(rows)], close.into())
    }
}

pub fn parse(formula: &str) -> Nodes {
    Reader { rest: formula.trim(), depth: 0 }.nodes(&[])
}

const RAISED: (&str, &str) = ("0123456789+−-=()nixabcdekmoptuvyzT′ ", "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁻⁼⁽⁾ⁿⁱˣᵃᵇᶜᵈᵉᵏᵐᵒᵖᵗᵘᵛʸᶻᵀ′ ");
const LOWERED: (&str, &str) = ("0123456789+−-=()aeoxhklmnpstijruv ", "₀₁₂₃₄₅₆₇₈₉₊₋₋₌₍₎ₐₑₒₓₕₖₗₘₙₚₛₜᵢⱼᵣᵤᵥ ");

/// Small raised or lowered signs, or `^(...)` for those that do not exist.
fn script(nodes: &Nodes, (from, to): (&str, &str), mark: char) -> String {
    let text = plain(nodes);
    if text.is_empty() {
        return text;
    }
    let small = |c: char| from.chars().position(|known| known == c).and_then(|at| to.chars().nth(at));
    let is_one = text.chars().count() == 1;
    match text.chars().filter(|c| *c != ' ').map(small).collect::<Option<String>>() {
        Some(small) => small,
        None if is_one => format!("{mark}{text}"),
        None => format!("{mark}({text})"),
    }
}

fn plain(nodes: &Nodes) -> String {
    let in_brackets = |nodes: &Nodes| {
        let text = plain(nodes);
        if text.trim().contains([' ', '/']) { format!("({text})") } else { text }
    };
    nodes
        .iter()
        .map(|node| match node {
            Node::Letter(text) | Node::Sign(text) | Node::Big(text) => text.clone(),
            Node::Fraction(top, bottom) => format!("{}/{}", in_brackets(top), in_brackets(bottom)),
            Node::Root(index, inside) => format!("{}√{}", script(index, RAISED, ' ').trim(), in_brackets(inside)),
            Node::Script { base, above, below } => {
                let base = plain(&vec![(**base).clone()]);
                format!("{base}{}{}", script(below, LOWERED, '_'), script(above, RAISED, '^'))
            }
            Node::Fence(open, inside, close) => format!("{open}{}{close}", plain(inside)),
            Node::Grid(rows) => {
                let row = |row: &Vec<Nodes>| row.iter().map(plain).collect::<Vec<_>>().join(" ");
                rows.iter().map(row).collect::<Vec<_>>().join("; ")
            }
        })
        .collect()
}

/// A formula as text for the middle of a line.
pub fn inline(formula: &str) -> String {
    plain(&parse(formula))
}

/// A formula for web pages, in the language browsers know for this.
pub fn mathml(formula: &str, is_block: bool) -> String {
    let display = if is_block { " display=\"block\"" } else { "" };
    format!("<math{display}>{}</math>", row(&parse(formula)))
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn row(nodes: &Nodes) -> String {
    format!("<mrow>{}</mrow>", nodes.iter().map(element).collect::<String>())
}

fn element(node: &Node) -> String {
    let sign = |text: &str| {
        let short = text.trim();
        match short {
            "" => "<mspace width=\"0.3em\"/>".to_string(),
            _ if short.chars().all(|c| c.is_ascii_digit() || c == '.') => format!("<mn>{short}</mn>"),
            _ if short.chars().any(char::is_alphabetic) => format!("<mtext>{}</mtext>", escape(text)),
            _ => format!("<mo>{}</mo>", escape(short)),
        }
    };
    match node {
        Node::Letter(text) => format!("<mi>{}</mi>", escape(text)),
        Node::Sign(text) | Node::Big(text) => sign(text),
        Node::Fraction(top, bottom) => format!("<mfrac>{}{}</mfrac>", row(top), row(bottom)),
        Node::Root(index, inside) if index.is_empty() => format!("<msqrt>{}</msqrt>", row(inside)),
        Node::Root(index, inside) => format!("<mroot>{}{}</mroot>", row(inside), row(index)),
        Node::Script { base, above, below } => {
            let is_big = matches!(**base, Node::Big(_));
            let base = element(base);
            match (above.is_empty(), below.is_empty(), is_big) {
                (false, false, true) => format!("<munderover>{base}{}{}</munderover>", row(below), row(above)),
                (false, false, false) => format!("<msubsup>{base}{}{}</msubsup>", row(below), row(above)),
                (true, _, true) => format!("<munder>{base}{}</munder>", row(below)),
                (true, _, false) => format!("<msub>{base}{}</msub>", row(below)),
                (false, true, _) => format!("<msup>{base}{}</msup>", row(above)),
            }
        }
        Node::Fence(open, inside, close) => {
            let fence = |text: &str| if text.is_empty() { String::new() } else { format!("<mo>{}</mo>", escape(text)) };
            format!("<mrow>{}{}{}</mrow>", fence(open), row(inside), fence(close))
        }
        Node::Grid(rows) => {
            let line = |cells: &Vec<Nodes>| {
                let cells: String = cells.iter().map(|cell| format!("<mtd>{}</mtd>", row(cell))).collect();
                format!("<mtr>{cells}</mtr>")
            };
            format!("<mtable>{}</mtable>", rows.iter().map(line).collect::<String>())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formulas_in_a_line_become_text() {
        for (formula, expected) in [
            ("x^2 + y_1", "x² + y₁"),
            (r"\frac{a+b}{2}", "(a + b)/2"),
            (r"E = mc^2", "E = mc²"),
            (r"\sqrt[3]{x}", "³√x"),
            (r"\alpha \leq \infty", "α ≤ ∞"),
            (r"\sum_{i=1}^{n} i", "∑ᵢ₌₁ⁿi"),
            (r"a^{Q}", "a^Q"),
            (r"\text{speed} \cdot t", "speed · t"),
            (r"\unknown{x}", "unknownx"),
            (r"\left( x \right)", "(x)"),
            ("f'(x)", "f′(x)"),
        ] {
            assert_eq!(inline(formula), expected, "{formula}");
        }
    }

    #[test]
    fn formulas_for_the_web() {
        assert_eq!(
            mathml(r"\frac{a}{2} < x^2", false),
            "<math><mrow><mfrac><mrow><mi>a</mi></mrow><mrow><mn>2</mn></mrow></mfrac><mo>&lt;</mo><msup><mi>x</mi><mrow><mn>2</mn></mrow></msup></mrow></math>"
        );
        let text = mathml(r"\text{<script>} \sum_{i}^{n}", true);
        assert!(!text.contains("<script") && text.contains("munderover") && text.contains("block"), "{text}");
    }
}

//! Build an office file from its text source: `cargo run --example office_build -- deck.md deck.pptx`
//! Also writes the preview page next to it (`deck.pptx.html`).
use jackson_lib::office;

fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let [src, out] = a.as_slice() else { anyhow::bail!("usage: office_build <source> <out.pptx|out.docx|out.xlsx>") };
    let kind = office::kind_of(out).ok_or_else(|| anyhow::anyhow!("output must be .pptx, .docx or .xlsx"))?;
    let b = office::build(kind, &std::fs::read_to_string(src)?)?;
    std::fs::write(out, &b.bytes)?;
    std::fs::write(format!("{out}.html"), &b.html)?;
    println!("{out}: {}", b.summary);
    b.warnings.iter().for_each(|w| println!("warning: {w}"));
    Ok(())
}

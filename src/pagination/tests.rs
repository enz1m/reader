use super::*;

fn chapter(n: usize, words: usize) -> Vec<ReadingParagraph> {
    let mut paras = Vec::new();
    let mut offset = 0usize;
    for i in 0..n {
        let text = (0..words)
            .map(|w| format!("word{:04}", i * words + w))
            .collect::<Vec<_>>()
            .join(" ");
        let len = text.chars().count();
        paras.push(ReadingParagraph {
            chapter: 0,
            para_index: i,
            text,
            spans: Vec::new(),
            char_start: offset,
            char_end: offset + len,
        });
        offset += len + 1; // the newline between paragraphs
    }
    paras
}

fn metrics() -> PageMetrics {
    PageMetrics::for_window(720.0, 900.0, 18.0, 1.5)
}

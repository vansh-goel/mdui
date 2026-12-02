# mdui demo

A tiny tour of what `mdui` renders. Try: `mdui demo.md`

## Text styles

This paragraph has **bold**, *italic*, ***both***, ~~strikethrough~~,
`inline code`, and a [link to Rust](https://www.rust-lang.org).

## Lists

1. Ordered items
2. With numbers
   - Nested bullets
   - At two levels
- [x] Done task
- [ ] Open task

## Quote

> Blocks of wisdom
> appear here.

## Code

```rust
fn main() {
    println!("hello from a fenced block");
}
```

## Mermaid

```mermaid
flowchart LR
    A[Markdown] --> B[mdui] --> C[Terminal]
```

```mermaid
pie title Document contents
    "Text" : 70
    "Diagrams" : 30
```

## Table

| Feature | Status |
|---------|-------:|
| Pager   |    ✅ |
| Colors  |    ✅ |

---

*That's all — press `q` to quit the pager.*

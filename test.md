# Richmark Feature Showcase

A comprehensive Markdown test document covering every formatting, layout, and diagram feature supported by Richmark.

Jump to a section: [Headings](#headings), [Inline Formatting](#inline-formatting), [Links and Autolinks](#links-and-autolinks), [Lists](#lists), [Blockquotes](#blockquotes), [Code Blocks](#code-blocks), [Tables](#tables), [Mathematics](#mathematics), [Mermaid Diagrams](#mermaid-diagrams), [Flowchart.js Diagrams](#flowchartjs-diagrams), [Images](#images), and [Footnotes](#footnotes).

---

## Headings

# Heading Level 1
## Heading Level 2
### Heading Level 3
#### Heading Level 4
##### Heading Level 5
###### Heading Level 6

### Heading with **bold**, *italic*, `code`, and $x^2$ ###

---

## Paragraphs and Line Breaks

This is a standard multi-line paragraph.
Soft line breaks inside a paragraph wrap naturally when rendered in paragraph mode,
while remaining editable in source view.

This line ends with two trailing spaces  
so the next line starts after a hard line break.

This line ends with a backslash\
so the next line also starts after a hard line break.

---

## Inline Formatting

- Bold with asterisks: **strong emphasis**
- Bold with underscores: __strong emphasis__
- Italic with asterisks: *subtle emphasis*
- Italic with underscores: _subtle emphasis_
- Bold and italic combined: ***bold and italic***
- Strikethrough: ~~deprecated syntax~~
- Inline code: `let value = document.block_count();`
- Underline: <u>underlined text</u>
- Superscript: E = mc<sup>2</sup> and 2<sup>10</sup> = 1024
- Subscript: H<sub>2</sub>O and CO<sub>2</sub>
- Nested styles: **bold with *italic*, `inline code`, <u>underline</u>, and ~~strikethrough~~**
- Escaped punctuation: \*asterisks\*, \_underscores\_, \`backticks\`, \[brackets\], \$100, and \\backslash
- Unicode and emoji: 🚀 Richmark ✨ supports Café, naïve, 日本語, 한국어, and 🧪 emojis.

---

## Links and Autolinks

### Inline Links

- Standard link: [Rust Programming Language](https://www.rust-lang.org)
- Link with double-quoted title: [CommonMark Spec](https://spec.commonmark.org "CommonMark Specification")
- Link with single-quoted title: [GitHub Flavored Markdown](https://github.github.com/gfm/ 'GFM Specification')
- Link with parenthesized title: [Cargo Book](https://doc.rust-lang.org/cargo/ (The Cargo Book))
- Link with angle-bracket destination: [Example Path](<https://example.com/docs/getting started>)
- Link with balanced parentheses: [Rust on Wikipedia](https://en.wikipedia.org/wiki/Rust_(programming_language))
- Link with formatted label: [**Bold** and `code` link](https://example.com/formatted)
- Internal heading anchor: [Return to Top](#richmark-feature-showcase)

### Reference-Style Links

- Full reference link: [Visit Example][example-site]
- Collapsed reference link: [Rust Docs][]
- Shortcut reference link: [MDN Web Docs]

### Autolinks

- Angle-bracket URL: <https://example.com/angle-autolink>
- Angle-bracket email: <hello@example.com>
- Bare HTTPS URL: https://example.com/bare/path?query=1&sort=asc
- Bare HTTP URL: http://example.org/status
- Bare www URL: www.example.net/guide
- Bare email address: support@example.com

---

## Lists

### Unordered Lists

- Dash item one
- Dash item two
  - Nested level 2 item A
  - Nested level 2 item B
    - Nested level 3 item
* Asterisk item
+ Plus item with **bold**, *italic*, `code`, and [a link](https://example.com)

### Ordered Lists

1. First ordered step
2. Second ordered step
   1. Nested ordered sub-step one
   2. Nested ordered sub-step two
3. Third ordered step

1) Ordered item using parenthesis delimiter
2) Second item using parenthesis delimiter

### Task Lists

- [x] Parse headings, paragraphs, and inline marks
- [X] Render tables, code blocks, and blockquotes
- [ ] Add custom keyboard shortcuts
  - [x] Nested completed subtask
  - [ ] Nested pending subtask with inline math $f(x) = x + 1$

---

## Blockquotes

> Simple single-line blockquote with **bold** and `code`.

> Multi-line blockquote that continues on a second line
> and wraps cleanly into a single quoted paragraph.
> 
> Second paragraph inside the same blockquote.

> Level 1 quote
> > Level 2 nested quote
> > > Level 3 deeply nested quote

---

## Horizontal Rules

Three hyphens:

---

Three asterisks:

***

Three underscores:

___

---

## Code Blocks

### Rust

```rust
fn fibonacci(count: usize) -> Vec<u64> {
    let mut sequence = vec![0, 1];
    while sequence.len() < count {
        let len = sequence.len();
        sequence.push(sequence[len - 1] + sequence[len - 2]);
    }
    sequence.truncate(count);
    sequence
}
```

### TypeScript

```typescript
interface DocumentSummary {
  title: string;
  words: number;
  updatedAt: Date;
}

export function formatSummary(summary: DocumentSummary): string {
  return `${summary.title} (${summary.words} words)`;
}
```

### Python

```python
def normalize_scores(values: list[float]) -> list[float]:
    peak = max(values, default=1.0)
    return [round(value / peak, 3) for value in values]
```

### JSON

```json
{
  "name": "richmark",
  "features": ["gfm", "math", "mermaid", "flowchart"],
  "version": 1
}
```

### Tilde Fence (TOML)

~~~toml
[editor]
paragraph_mode = true
soft_breaks_visible = false
~~~

### Plain Fence (No Language)

```
Plain preformatted text block
with preserved   spacing and line breaks.
```

### Nested Fence (Four Backticks)

````markdown
```bash
echo "Nested code fence inside Markdown"
```
````

---

## Tables

### Column Alignments and Inline Formatting

| Feature | Alignment | Status | Example |
| :--- | :---: | ---: | :--- |
| Inline styles | Center | 100% | **Bold**, *italic*, ~~strike~~, `code` |
| Escaped pipes | Center | 100% | `a \| b` stays in one cell |
| Multi-line cell | Center | 100% | First line<br>Second line |
| Inline math | Center | 100% | $\int_0^1 x^2\,dx = \frac{1}{3}$ |
| Links | Center | 100% | [CommonMark][example-site] |

### Compact Numeric Table

| Metric | Q1 | Q2 | Q3 | Q4 |
| --- | ---: | ---: | ---: | ---: |
| Active Users | 1,240 | 1,890 | 2,510 | 3,420 |
| Latency (ms) | 42 | 36 | 29 | 24 |
| Uptime (%) | 99.91 | 99.95 | 99.98 | 99.99 |

---

## Mathematics

### Inline Math and Currency Safety

Euler's identity is $e^{i\pi} + 1 = 0$, the quadratic formula is $x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}$, and Greek symbols such as $\alpha + \beta = \gamma$ render inline.

Currency values like $5 and $10 remain plain text rather than inline math.

### Single-Line Display Math

$$a^2 + b^2 = c^2$$

### Multi-Line Display Math

$$
\sum_{k=1}^{n} k^2 = \frac{n(n+1)(2n+1)}{6}
$$

### Fenced Math Block

```math
\begin{bmatrix}
1 & 0 & 0 \\
0 & \cos\theta & -\sin\theta \\
0 & \sin\theta & \cos\theta
\end{bmatrix}
```

---

## Mermaid Diagrams

### Flowchart

```mermaid
flowchart TD
    A[Markdown Source] --> B{Parser}
    B -->|Block| C[Document Tree]
    B -->|Inline| D[Styled Spans]
    C --> E[Layout Engine]
    D --> E
    E --> F([GPUI Canvas])
```

### Sequence Diagram

```mermaid
sequenceDiagram
    participant User
    participant Editor
    participant Codec
    User->>Editor: Type Markdown
    Editor->>Codec: Project source buffer
    Codec-->>Editor: Styled blocks & inline spans
    Editor-->>User: Render updated document
```

### State Diagram

```mermaid
stateDiagram-v2
    [*] --> Clean
    Clean --> Dirty: User edits buffer
    Dirty --> Clean: Save file
    Clean --> Clean: External auto-reload
    Dirty --> Conflict: External file change
    Conflict --> Clean: Reload from disk
    Conflict --> Dirty: Dismiss warning
```

### Entity-Relationship Diagram

```mermaid
erDiagram
    DOCUMENT ||--o{ BLOCK : contains
    BLOCK ||--o{ SPAN : formats
    DOCUMENT ||--o{ FOOTNOTE : references
```

---

## Flowchart.js Diagrams

```flowchart
start=>start: Open Markdown File
load=>inputoutput: Read UTF-8 Source
check=>condition: Valid Syntax?
parse=>subroutine: Project Rich Blocks
fallback=>operation: Show Raw Source
done=>end: Render Editor

start->load->check
check(yes)->parse->done
check(no)->fallback->done
```

---

## Images

Inline image:

![Placeholder diagram](https://example.com/assets/diagram.png "Sample Diagram")

Reference-style image:

![Reference banner][banner-img]

Linked image:

[![Status badge](https://example.com/assets/badge.png)](https://example.com/status)

---

## Footnotes

Richmark supports numeric footnotes[^1] as well as named footnotes[^multi-para] with multi-line definitions.

[^1]: A concise single-line footnote with *italic* text and `inline code`.
[^multi-para]: First paragraph of a named footnote.

    Second indented paragraph inside the same footnote definition.

[example-site]: https://example.com "Example Domain"
[Rust Docs]: https://docs.rs
    "Rust Crate Documentation"
[MDN Web Docs]: https://developer.mozilla.org "MDN Web Docs"
[banner-img]: https://example.com/assets/banner.png "Sample Banner"

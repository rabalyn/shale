---
toc: true
---
# All features

Plain paragraph with **bold**, *italic*, ~~strike~~, `code`, ==marked==, H<sub>2</sub>O, x<sup>2</sup>, a [web link](https://example.org/), a [[Other note]] link, a footnote[^1] and special signs {{ [[ ** // | = ~.

line one  
line two

> [!note] With a title
> First paragraph.
>
> Second paragraph.
>
> - one
> - two
>
> Last paragraph.

> [!warning]
> Only text, no title.

> [!tip] List only
> - a
>   - b
> 1. c

> [!danger] With code
> ```rust
> fn main() {
>
>     println!("x");
> }
> ```

> [!info] Nested
> Outer.
>
> > [!bug] Inner
> > Inner text.

> [!example]
> | A | B |
> |---|---|
> | 1 | 2 |

## Tables

| Name | Value | Note |
|---|:-:|--:|
| a | 1 | x |
|   |   |   |
| b |   | **bold** |
| c \| d | `code` | [[Other note]] |

Text right after.

| Empty head | |
|---|---|
| | |

## Lists

- one
  - nested
    1. deep
- two

  a second paragraph of two
- [ ] open task
- [x] done task

1. first
2. second

## Quote, rule, code

> A quote
>
> second paragraph of it
>> nested quote

---

```python
def f():

    return 1
```

$$
E = mc^2
$$

Inline $a^2$ math.

Term
: Definition

![[pic.png]]

![A sea](pic.png "Sea view")

> [!gallery]
> ![[pic.png]]
> ![[pic.png|100]]

```mermaid
graph TD
  A --> B
```

![[Other note]]

[^1]: The footnote text.


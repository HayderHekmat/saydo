# Third-party notices

## mattpocock/skills

The built-in skill templates in `crates/valence-tools/templates/` are adapted (shortened and
rewritten for this harness) from the skills collection at <https://github.com/mattpocock/skills>.

Licence: MIT License

Copyright (c) 2026 Matt Pocock

Adapted files:

| Template | Adapted from |
| --- | --- |
| `crates/valence-tools/templates/tdd.md` | `skills/engineering/tdd/SKILL.md` |
| `crates/valence-tools/templates/diagnosing-bugs.md` | `skills/engineering/diagnosing-bugs/SKILL.md` |
| `crates/valence-tools/templates/grilling.md` | `skills/productivity/grilling/SKILL.md` |
| `crates/valence-tools/templates/code-review.md` | `skills/engineering/code-review/SKILL.md` |
| `crates/valence-tools/templates/domain-modeling.md` | `skills/engineering/domain-modeling/SKILL.md`, `GLOSSARY-FORMAT.md`, `ADR-FORMAT.md` |
| `crates/valence-tools/templates/research.md` | `skills/engineering/research/SKILL.md` |

Licence text of the source:

```
MIT License

Copyright (c) 2026 Matt Pocock

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Fonts: Space Grotesk, Space Mono

The web UI bundles the Latin subsets of two fonts in `crates/valence-ui/assets/fonts/`, taken
from the Fontsource npm packages (`@fontsource-variable/space-grotesk` 5.3.1 and
`@fontsource/space-mono` 5.3.1). They are served by the UI
server itself, so nothing is loaded from the network.

Licence: SIL Open Font License, Version 1.1. The full text and copyright lines are in
`crates/valence-ui/assets/fonts/OFL.txt`.

- Space Grotesk: Copyright 2020 The Space Grotesk Project Authors
- Space Mono: Copyright 2016 The Space Mono Project Authors

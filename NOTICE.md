# Notices

## Saydo license and trademarks

Saydo is licensed under the Apache License, Version 2.0 (see `LICENSE`).

The name **"Saydo"** and the **Saydo logo** are trademarks of the author and are **not** licensed under the Apache License 2.0. You may fork, modify, and redistribute the code under the Apache License 2.0, but you may not use the Saydo name or logo to imply endorsement or present a modified distribution as the official Saydo release.

# Third-party notices

## mattpocock/skills

The built-in skill templates in `crates/saydo-tools/templates/` are adapted (shortened and
rewritten for this harness) from the skills collection at <https://github.com/mattpocock/skills>.

Licence: MIT License

Copyright (c) 2026 Matt Pocock

Adapted files:

| Template | Adapted from |
| --- | --- |
| `crates/saydo-tools/templates/tdd.md` | `skills/engineering/tdd/SKILL.md` |
| `crates/saydo-tools/templates/diagnosing-bugs.md` | `skills/engineering/diagnosing-bugs/SKILL.md` |
| `crates/saydo-tools/templates/grilling.md` | `skills/productivity/grilling/SKILL.md` |
| `crates/saydo-tools/templates/code-review.md` | `skills/engineering/code-review/SKILL.md` |
| `crates/saydo-tools/templates/domain-modeling.md` | `skills/engineering/domain-modeling/SKILL.md`, `GLOSSARY-FORMAT.md`, `ADR-FORMAT.md` |
| `crates/saydo-tools/templates/research.md` | `skills/engineering/research/SKILL.md` |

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

## Fonts: Inter, JetBrains Mono

The web UI bundles the Latin subsets of two variable fonts (weight axis only) in
`crates/saydo-ui/assets/fonts/`, taken from the Fontsource npm packages
(`@fontsource-variable/inter` 5.3.2 and `@fontsource-variable/jetbrains-mono` 5.3.1). They are
served by the UI server itself, so nothing is loaded from the network.

Licence: SIL Open Font License, Version 1.1. The full text and copyright lines are in
`crates/saydo-ui/assets/fonts/OFL.txt`.

- Inter: Copyright 2016 The Inter Project Authors (https://github.com/rsms/inter)
- JetBrains Mono: Copyright 2020 The JetBrains Mono Project Authors (https://github.com/JetBrains/JetBrainsMono)

## Hugging Face safeagents

The loopback safety proxy's inbound tool-call inspection and rewrite design is
inspired by https://github.com/huggingface/safeagents (Apache-2.0). No source
files were copied; only the approach.

## agent-firewall

Not a dependency. Documented as a related MCP-stdio security boundary
(https://github.com/RobinALG87/agent-firewall, MIT) for comparison only;
Saydo's durable taint concept took inspiration from the idea, with no code copied.

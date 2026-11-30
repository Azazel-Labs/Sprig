# Changelog

## 0.1.0 — Sprig: the headless pipeline (M0)

The first version: an HTML and CSS subset in, a PNG out, and a diagnostic for everything in between.

- **Markup.** A strict HTML-shaped parser: lowercase tags, closed elements, quoted attributes, entities, comments,
  `<style>`, `<link rel="stylesheet">` and `style` attributes. Every problem is a diagnostic with a code and a span,
  and unknown elements and attributes suggest the nearest real one.
- **CSS.** A tokenizer, style sheets, selectors (type, class, id, attribute, compound, descendant, child and nine
  pseudo-classes), and a rule-indexed cascade with inheritance, custom properties and `var()`. 97 properties parse
  to typed computed values, and shorthands expand. Planned properties warn with their milestone, and
  unsupported ones say why.
- **Layout.** Block, flex and grid through taffy, with text measured by shaping: whitespace collapsing, `<br>`,
  `white-space`, `text-align`, `line-height`, and min- and max-content sizes.
- **Text.** Glyphux shaping and line breaking, with Inter 4.1 built in (variable weight, upright and italic; Latin,
  Greek, punctuation, arrows and symbols). Hosts register their own fonts by family name.
- **Paint.** A display list of rounded-rect fills (solid colors, linear and radial gradients), per-side borders
  (solid, dashed), outer and inset box shadows, glyph runs, clips and opacity layers. The root's or body's
  background becomes the canvas. The CPU reference renderer draws the list with analytic coverage.
- **The `sprig` command:** `render` to PNG at any scale, `check` with text or JSON diagnostics, `dump` of the
  laid-out boxes, and `spec`, the supported subset as JSON.

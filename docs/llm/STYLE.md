# `docs/llm` Style

Documents in `docs/llm` are decision records: they capture *why* a design choice
was made, not how the code currently works (that lives in `docs/NOTES.md` and the
code itself). One document per decision. Keep them succinct and technical —
assume the reader knows the codebase.

## Structure

Every document follows this skeleton:

```
# Title
###### <date/time>

tl;dr summary in 5 sentences or less

## <Context header>

## <Solution header>

Describe the proposed or implemented solution.

If implemented, include implementation details.

### <Solution subheaders, if needed>

...

## <Consequences header>

Any pro/con upshots, consequences, future considerations that don't belong in further work

### <Consequence subheaders, if needed>

...

## Future work

Any future work this introduced, work this solution defers
```

## Rules

- **Title** is an `h1` naming the decision, immediately followed by an `h6`
  (`######`) date/time stamp in `YYYY-MM-DD HH:MM TZ` form (when the record was
  written).
- **tl;dr** comes before the first `##` header — no header of its own — and is
  five sentences or fewer. It must stand alone: a reader should grasp the
  decision from it without reading further.
- **Context** states the problem and constraints that forced the decision. No
  solution here.
- **Solution** describes what was proposed or implemented. If implemented,
  include implementation details (types, signatures, where it lives). Use `###`
  subheaders to break up a multi-part solution.
- **Consequences** records pro/con upshots and trade-offs that are *settled* —
  things that follow from the decision now. Use `###` subheaders if needed.
- **Future work** lists only what this decision *introduced or deferred* —
  open questions, optimizations punted, follow-on work. Do not put settled
  trade-offs here; those go under Consequences.
- Header names are flexible ("Context"/"Background", "Solution"/"Approach") but
  the order and intent are fixed.
- Prefer prose and small code/ASCII sketches over large code dumps. Link to code
  by path, don't paste it wholesale.

## Example

See [origin-discovery.md](origin-discovery.md) for a representative record.

---
name: pull-request
description: Prepare, create or update a CamDump3000 pull request, including drafts and nonvisual changes. Get an independent first-principles review and present PNG diagrams, verification results, decisions and real screenshots.
---

# Prepare a CamDump3000 pull request

Identify the target branch, merge base and proposed head. Inspect the full diff, including local changes intended for the PR. Preserve reviewer context, issue links and the status of existing PRs. Default new PRs to draft. A request for a local draft or review does not authorize publishing.

## Get a first-principles review

Before creating or updating the PR, request a read-only independent reviewer with `model="gpt-6.2-sol"` and `fork_turns="none"` where available. Give the reviewer the original request, acceptance criteria, non-goals, base, proposed head, relevant working changes and evidence. Ask them to inspect the actual code and tests. If that model is unavailable, disclose that its review remains pending. Label any additional review by who performed it.

Have the reviewer describe the smallest observable outcome that solves the problem. Trace the diff to that result. Identify what must keep working, especially consent, selected volume identity and the last verified copy. Ask which current requirement would break without each new abstraction, dependency or special case.

Order findings by impact with file and line references.

- **Must fix** identifies a concrete failure, its impact and the smallest correction.
- **Simplify** identifies removable complexity and a check that proves behavior survives.
- **Needs human review** states an unresolved question, tradeoff and whether it blocks merging.

Reproduce findings, address confirmed problems in scope, rerun affected checks and request a fresh look at the revisions. Refresh the diff and evidence after new commits. State when review found no actionable issues.

## Assemble the body in order

1. **Change PNG** goes on the very first line as an embedded Markdown image with descriptive alt text. Show the trigger, changed behavior and observable outcome. For tooling show the changed workflow.
2. **Architecture PNG** goes immediately below when components, dependencies, persistence, trust boundaries, data flow or distribution change. Label connections and the part that changed.
3. **Summary** explains the user outcome, tradeoffs, related issues and any setup, compatibility or catalog implications.
4. **Verification** lists the actual commands, platform and results from [verify-camdump3000](../verify-camdump3000/SKILL.md) and, when relevant, [verify-import-integrity](../verify-import-integrity/SKILL.md). Separate failures, skips and pending checks. Distinguish synthetic fixtures, cross-builds and native device runs.
5. **First-principles review** names the reviewer, verdict, fixes, simplifications and remaining questions with code locations.
6. **Screenshots** show real changed states with alt text and a caption for each. For nonvisual work capture the relevant test, tool output or rendered document. A diagram alone cannot establish the outcome.

## Prepare and check PNGs

Draw the actual flow on an opaque background with short labels, clear arrows, ink text and teal accents. Show meaning independently of color. Inspect at about 760 pixels wide for contrast, clipping and legibility. Avoid Mermaid and screenshots of diagram source.

One macOS option is a self-contained SVG with a 1600-pixel width and a matching viewBox. Use a fresh output name with the [local renderer](scripts/render-png.swift).

```sh
swift .agents/skills/pull-request/scripts/render-png.swift artifacts/change.svg artifacts/change.png
```

On Windows export a PNG at the same scale from a local diagram editor. Keep evidence under ignored `artifacts/`. Inspect every image for names, volume IDs, paths, recording dates, footage, credentials and private logs. Recapture with synthetic inputs where needed.

When authorized to publish, attach images directly to the PR. With a GitHub CLI that lists `--attach` in help, pair each Markdown path such as `![Copy preserves the camera file](./artifacts/change.png)` with `--attach ./artifacts/change.png` on `gh pr create` or `gh pr edit`. Preserve unchanged attachment URLs. Avoid committing evidence or using expiring CI links.

Check the rendered PR, order, PNG content and access for the intended audience, including anonymous access for public repos. If an upload partially succeeds, inspect the existing PR and repair missing evidence there. Report any gaps and never fabricate results.

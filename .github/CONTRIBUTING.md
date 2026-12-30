# Contributing

Nimbeam is small and fast. Changes should keep it that way.

## Before you start

1. Open an issue, or pick an open one. **Every pull request needs one.**
2. Fork the repository and branch from `dev`. Branches are not created here.

## Pull requests

- **One change, kept small.** Over 800 changed lines are refused. Split them.
- **At most two open pull requests** per person. Finish one before the next.
- **No large changes of the interface**, unless the issue agreed on them. Add pictures from before and after.
- **No slowdown.** Starting, typing, scrolling and memory stay as good as they were.
- **Test it.** Run the checks below and try the change by hand in the app.
- **A person reviews the code before the pull request is opened.** AI tools are welcome, but you have read every line, understand it and answer for it.
- **No AI co-authors** and no "Generated with" lines in commits or descriptions.

The title is `type: subject`, for example `fix: keep the draft after a restart`. Types are `feat`, `fix`, `perf`, `refactor`, `docs`, `test`, `build`, `ci` and `chore`. The description names the issue with `Closes #123`, or `Part of #123` if more follows.

## Checks

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

Texts of the interface go through `t!("…")` and need their Chinese in `crates/nimbeam-locale/zh-Hans.json`. After a change of texts, run `NIMBEAM_TEXTS=1 cargo test -p nimbeam-locale`.

## Security

Report a weakness [privately](https://github.com/Niox1337/nimbeam/security/advisories/new), not in an issue.

## License

Contributions are licensed under the [AGPL-3.0](../LICENSE).

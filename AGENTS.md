# Branch workflow

Unless Andrew requests a narrower scope, complete this workflow for each change.

1. Fetch `gitea`, check branch tracking and record the starting branch. Preserve
   unrelated work.
2. Make shared changes on `nusb`. Port them to `libusb` in a separate commit.
   Keep CLI behavior, exit codes, tests, shared documentation and these rules
   consistent. Preserve each backend's USB implementation and dependencies.
   Keep backend-specific fixes on the affected implementation.
3. On each changed implementation branch, run `cargo fmt --check`,
   `cargo test --locked` and `cargo clippy --locked --all-targets -- -D warnings`.
   Report which camera behaviors were tested on hardware.
4. Keep `main` at the exact same commit as `nusb`. From `main`, run
   `git merge --ff-only nusb`. If the histories diverge, investigate and
   preserve both branches' work. Never force-push to synchronize them.
5. Push the updated branches to `gitea`. Verify the remote tips match their
   local commits and that remote `main` and `nusb` are identical. Return to
   the starting branch and check the working tree.

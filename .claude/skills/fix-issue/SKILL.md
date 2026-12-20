---
name: fix-issue
description: Implement a GitHub issue end to end. Creates a branch off an up-to-date origin/main, reads the issue, implements it, commits, pushes, opens a PR and reports back. Use when the user asks to fix, implement or resolve a GitHub issue by number or URL.
argument-hint: <issue-number-or-url>
disable-model-invocation: true
---

# Fix a GitHub issue

Issue: `$ARGUMENTS`

Work through the steps in order. Stop and ask the user if a step fails in a way you can't resolve safely. Don't force-push, discard changes or skip hooks to get past a problem.

## 1. Resolve the issue

- Accept a bare number (`42`, `#42`) or a URL (`https://github.com/<owner>/<repo>/issues/42`). Pull out the number.
- If no argument was given, ask for one and stop.
- If the URL points to a different repo than `origin`, tell the user and stop.

## 2. Check the working tree

- Run `git status --porcelain`. If there are uncommitted changes, stop and ask the user what to do with them. Don't stash or discard them yourself.

## 3. Read the issue

```sh
gh issue view <n> --json number,title,body,labels,comments,state,url
```

- If the issue is closed, say so and ask before going on.
- Read the body and every comment. Note the acceptance criteria and any decisions made in the discussion.
- If the issue is too vague to act on, ask the user to clarify before you write any code.

## 4. Create the branch, up to date with origin/main

Never work on `main`.

```sh
git fetch origin
```

- Branch name: `issue-<n>-<short-kebab-slug-of-title>` (keep it under ~50 characters).
- If the branch doesn't exist yet, create it from the latest remote main:
  ```sh
  git switch -c <branch> origin/main
  ```
- If it already exists (picking up earlier work), switch to it and rebase onto origin/main when it's behind:
  ```sh
  git switch <branch>
  git rev-list --count HEAD..origin/main   # > 0 means behind
  git pull --rebase origin main
  ```
  If the rebase hits conflicts, resolve them when the right answer is clear. Otherwise run `git rebase --abort` and ask the user.
- Confirm you're not on main: `git branch --show-current`.

## 5. Implement

- Follow `CLAUDE.md`: keep conversion logic separate from the GUI and CLI, add full type hints, prefer the standard library.
- Keep the change scoped to the issue. Don't refactor unrelated code.
- Add or update tests when the project has them and the change can be tested.
- Before committing, make sure all of these pass, and fix what they report:
  ```sh
  uv run ruff format .
  uv run ruff check .
  uv run ty check
  ```

## 6. Commit

- Stage only the files you changed for this issue (`git add <paths>`, not `git add -A`).
- Write an imperative subject line (≤ 72 characters), a short body that says what changed and why, and a `Fixes #<n>` line.
- Add any commit attribution trailers your instructions require.

## 7. Push

```sh
git push -u origin <branch>
```

## 8. Open the PR

```sh
gh pr create --base main --head <branch> --title "<title>" --body "<body>"
```

- Title: concise, often the same as the commit subject.
- Body: a short summary of the change, how you verified it, and `Closes #<n>`. Add any PR attribution your instructions require.
- If a PR for the branch already exists, push to it instead of opening another, and report its URL.

## 9. Notify the user

End with a short message, no more than a few lines:

- the PR URL
- one line on what changed
- whether format, lint and type checks passed, and anything left open or worth reviewing

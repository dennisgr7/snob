#!/usr/bin/env bash
# Checks the messages of the commits in <base>..HEAD (git, in docs/release.md):
# the subject is an English sentence in the imperative, capitalized, with no
# `type:` or `type(scope):` prefix and no final period, and the message carries
# neither a Co-Authored-By trailer nor a "Generated with" line. A merge commit
# is exempt: git writes its message, not the author.
#
# Usage: tools/ci/commits.sh <base>        the commits since <base>
#        tools/ci/commits.sh --self-test   the checks on sample messages
#
# When this fails, reword the commit (`git commit --amend` for the last one,
# `git rebase -i <base>` for an earlier one) and push again. It is a check and
# never a hook: nothing here installs one.
set -euo pipefail

# Prints one line per problem with the message on stdin; prints nothing when
# the message is right.
problems() {
  local message subject
  message="$(cat)"
  subject="${message%%$'\n'*}"

  if [[ "$subject" =~ ^[A-Za-z]+(\([^\)]*\))?!?:([[:space:]]|$) ]]; then
    echo "the subject has a type prefix (\`${BASH_REMATCH[0]}\`): say what the change does for the person using snob, as a sentence"
  fi
  if [[ "$subject" == *. ]]; then
    echo "the subject ends in a period"
  fi
  if [[ ! "$subject" =~ ^[A-Z] ]]; then
    echo "the subject does not start with a capital letter"
  fi
  if grep -qiE '^[[:space:]]*co-authored-by:' <<<"$message"; then
    echo "the message has a Co-Authored-By trailer"
  fi
  if grep -qiE '^[[:space:]]*(🤖[[:space:]]*)?generated with' <<<"$message"; then
    echo "the message has a \"Generated with\" line"
  fi
}

self_test() {
  local failed=0 expect message got
  # Each sample is "ok" or "bad", a colon, then the message.
  while IFS= read -r -d '' sample; do
    expect="${sample%%:*}"
    message="${sample#*:}"
    got="$(problems <<<"$message")"
    if [[ "$expect" == ok && -n "$got" ]] || [[ "$expect" == bad && -z "$got" ]]; then
      echo "self-test: expected $expect, got '${got:-nothing}' for: ${message%%$'\n'*}" >&2
      failed=1
    fi
  done < <(printf '%s\0' \
    'ok:Link the skills where Claude Code reads them' \
    'ok:Say when another snob is reading a list

The body says why, with a trailing period.' \
    'ok:Take cargo-deny-action 2.1.5 and claude-code-action 1.0.291' \
    'ok:Snob CLI 0.9.1' \
    'ok:Offer the list: every person asked for it' \
    'ok:Explain why a "Co-Authored-By" trailer is refused' \
    'bad:fix(ig): handle 429' \
    'bad:feat: offer the reels viewer' \
    'bad:Fix: handle a missing list' \
    'bad:chore(deps)!: take the new release' \
    'bad:Handle a missing list.' \
    'bad:handle a missing list' \
    'bad:fixup! Handle a missing list' \
    'bad:Handle a missing list

Co-Authored-By: Someone <someone@example.com>' \
    'bad:Handle a missing list

co-authored-by: Someone <someone@example.com>' \
    'bad:Handle a missing list

🤖 Generated with a tool' \
    'bad:Handle a missing list

Generated with a tool')
  if [[ "$failed" -ne 0 ]]; then
    exit 1
  fi
  echo "self-test: ok"
}

if [[ "${1:-}" == "--self-test" ]]; then
  self_test
  exit 0
fi

base="${1:?usage: tools/ci/commits.sh <base> | --self-test}"
git rev-parse --verify --quiet "$base^{commit}" >/dev/null || {
  echo "commits: '$base' is not a commit here (a shallow checkout needs fetch-depth: 0)" >&2
  exit 2
}

# The day this check started. 37 commits made before it carry a trailer, the
# last on 2026-12-06, and a history already shared is not rewritten for them.
CHECKED_SINCE="2026-12-09T00:00:00Z"

bad=0
checked=0
while IFS= read -r -d '' sha; do
  checked=$((checked + 1))
  found="$(git show -s --format=%B "$sha" | problems)"
  if [[ -n "$found" ]]; then
    bad=$((bad + 1))
    git show -s --format='%h %s' "$sha" >&2
    while IFS= read -r line; do
      echo "    $line" >&2
    done <<<"$found"
  fi
done < <(git log --no-merges --since="$CHECKED_SINCE" --format=%H -z "$base..HEAD")

if [[ "$bad" -ne 0 ]]; then
  echo "commits: $bad of $checked commit message(s) break the rule on messages (git, in docs/release.md)" >&2
  exit 1
fi
echo "commits: $checked commit message(s) since $base keep the rule on messages"

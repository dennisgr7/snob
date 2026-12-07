#!/usr/bin/env bash
# Says which tests of the nextest run just made passed only on a retry: a
# warning on the run for each, and a list in the job's summary. A flaky test
# leaves the job green, so nothing else shows it.
#
# The argument names the run in the summary. Reads the report the `ci` profile
# writes (`.config/nextest.toml`) and removes it, so the next run's is its own.
set -euo pipefail

run="${1:-nextest}"
report="${NEXTEST_JUNIT:-target/nextest/ci/junit.xml}"
[ -f "$report" ] || exit 0

flaky="$(awk '
  /<testcase / {
    name = ""; binary = ""
    if (match($0, / name="[^"]*"/)) name = substr($0, RSTART + 7, RLENGTH - 8)
    if (match($0, / classname="[^"]*"/)) binary = substr($0, RSTART + 12, RLENGTH - 13)
  }
  /<flakyFailure/ && name != "" { print binary " " name; name = "" }
' "$report" | sort -u)"
rm -f "$report"
[ -n "$flaky" ] || exit 0

while IFS= read -r test; do
  echo "::warning title=Flaky test::$test passed only on a retry ($run)"
done <<<"$flaky"

if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
  {
    echo "### Passed only on a retry: $run"
    echo
    while IFS= read -r test; do
      echo "- \`$test\`"
    done <<<"$flaky"
    echo
  } >>"$GITHUB_STEP_SUMMARY"
fi

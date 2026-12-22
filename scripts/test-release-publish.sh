#!/usr/bin/env bash
# Tests for scripts/release-publish.sh with a stub `gh` on PATH; no network or token needed.
#   scripts/test-release-publish.sh
# `cond && ok || not_ok` is safe below: ok only echoes and always succeeds.
# shellcheck disable=SC2015
set -euo pipefail

script="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/release-publish.sh"
work="$(mktemp -d)"
trap 'rm -rf "${work}"' EXIT

mkdir -p "${work}/bin" "${work}/dist"
# The stub answers from STUB_TAG (absent | light:<sha> | annotated:<sha> | error),
# STUB_RELEASE (absent | present | error) and STUB_SUMS (published SHA256SUMS.txt),
# and logs every call to $GH_LOG.
cat > "${work}/bin/gh" <<'EOF'
#!/usr/bin/env bash
echo "gh $*" >> "${GH_LOG}"
case "$1 $2" in
    "api repos/o/r/git/ref/tags/"*)
        case "${STUB_TAG}" in
            absent) echo "gh: Not Found (HTTP 404)" >&2; exit 1 ;;
            error) echo "gh: Server Error (HTTP 502)" >&2; exit 1 ;;
            light:*) echo "commit ${STUB_TAG#light:}" ;;
            annotated:*) echo "tag tagobject" ;;
        esac ;;
    "api repos/o/r/git/tags/tagobject") echo "${STUB_TAG#annotated:}" ;;
    "api -X") exit 0 ;;
    "release view")
        case "${STUB_RELEASE}" in
            absent) echo "release not found" >&2; exit 1 ;;
            error) echo "gh: Server Error (HTTP 500)" >&2; exit 1 ;;
            present) echo '{"tagName":"t"}' ;;
        esac ;;
    "release download")
        while [[ $# -gt 0 ]]; do [[ "$1" == "--output" ]] && { printf '%s' "${STUB_SUMS}" > "$2"; }; shift; done ;;
    "release edit"|"release create") exit 0 ;;
    *) echo "unexpected gh call: $*" >&2; exit 99 ;;
esac
EOF
chmod +x "${work}/bin/gh"
printf 'aaa  skyline_program.so\nbbb  skyline_program.json\n' > "${work}/dist/SHA256SUMS.txt"
touch "${work}/dist/notes.md" "${work}/dist/skyline_program.so" "${work}/dist/skyline_program.json"

export PATH="${work}/bin:${PATH}" GH_LOG="${work}/gh.log" DIST="${work}/dist"
export TAG=testnet-v2.0.0-abc1234 GITHUB_SHA=abc1234full GITHUB_REPOSITORY=o/r
same_sums="$(cat "${work}/dist/SHA256SUMS.txt")"

passed=0
failed=0
ok() { passed=$((passed + 1)); echo "ok   - $1"; }
not_ok() { failed=$((failed + 1)); echo "FAIL - $1"; }

# run_case SUBCOMMAND: sets status, output and calls (the gh calls made).
run_case() {
    : > "${GH_LOG}"
    export GITHUB_OUTPUT="${work}/out"; : > "${GITHUB_OUTPUT}"
    status=0
    output="$("${script}" "$1" 2>&1)" || status=$?
    calls="$(cat "${GH_LOG}")"
}

STUB_TAG=absent STUB_RELEASE=absent STUB_SUMS="" run_case check
[[ ${status} -eq 0 ]] && grep -qx "mode=create" "${GITHUB_OUTPUT}" \
    && ok "new tag and release -> create" || not_ok "new tag and release -> create (${output})"

STUB_TAG="light:abc1234full" STUB_RELEASE=absent STUB_SUMS="" run_case check
[[ ${status} -eq 0 ]] && grep -qx "mode=create" "${GITHUB_OUTPUT}" \
    && ok "tag on this commit, no release -> create" || not_ok "tag on this commit, no release -> create (${output})"

STUB_TAG="light:otherCommit" STUB_RELEASE=absent STUB_SUMS="" run_case check
[[ ${status} -ne 0 && "${output}" == *"points at otherCommit"* ]] \
    && ok "tag on another commit fails" || not_ok "tag on another commit fails"

STUB_TAG="annotated:abc1234full" STUB_RELEASE=absent STUB_SUMS="" run_case check
[[ ${status} -eq 0 ]] && ok "annotated tag on this commit is accepted" || not_ok "annotated tag on this commit is accepted (${output})"

STUB_TAG="annotated:otherCommit" STUB_RELEASE=absent STUB_SUMS="" run_case check
[[ ${status} -ne 0 && "${output}" == *"points at otherCommit"* ]] \
    && ok "annotated tag on another commit fails" || not_ok "annotated tag on another commit fails"

STUB_TAG=error STUB_RELEASE=absent STUB_SUMS="" run_case check
[[ ${status} -ne 0 && "${output}" == *"HTTP 502"* ]] \
    && ok "tag lookup error fails closed" || not_ok "tag lookup error fails closed"

STUB_TAG=absent STUB_RELEASE=error STUB_SUMS="" run_case check
[[ ${status} -ne 0 && "${output}" == *"HTTP 500"* ]] \
    && ok "release lookup error fails closed" || not_ok "release lookup error fails closed"

STUB_TAG="light:abc1234full" STUB_RELEASE=present STUB_SUMS="${same_sums}"$'\n' run_case check
[[ ${status} -eq 0 ]] && grep -qx "mode=edit" "${GITHUB_OUTPUT}" \
    && ok "existing release, same checksums -> edit notes only" || not_ok "existing release, same checksums -> edit notes only (${output})"

STUB_TAG="light:abc1234full" STUB_RELEASE=present STUB_SUMS=$'zzz  skyline_program.so\nbbb  skyline_program.json\n' run_case check
[[ ${status} -ne 0 && "${output}" == *"different files"* ]] && ! grep -q "release upload\|release edit" <<< "${calls}" \
    && ok "existing release, different checksums fails, nothing replaced" || not_ok "existing release, different checksums fails, nothing replaced"

MODE=create STUB_TAG=absent STUB_RELEASE=absent STUB_SUMS="" run_case publish
[[ ${status} -eq 0 ]] && grep -q "api -X POST repos/o/r/git/refs -f ref=refs/tags/${TAG} -f sha=${GITHUB_SHA}" <<< "${calls}" \
    && grep -q "release create ${TAG} --repo o/r --verify-tag" <<< "${calls}" \
    && ok "create: tag made at GITHUB_SHA, release on that tag" || not_ok "create: tag made at GITHUB_SHA, release on that tag (${output})"

MODE=create STUB_TAG="light:abc1234full" STUB_RELEASE=absent STUB_SUMS="" run_case publish
[[ ${status} -eq 0 ]] && ! grep -q "git/refs" <<< "${calls}" \
    && ok "create: existing tag on this commit is reused" || not_ok "create: existing tag on this commit is reused"

MODE=create STUB_TAG="light:otherCommit" STUB_RELEASE=absent STUB_SUMS="" run_case publish
[[ ${status} -ne 0 && "${output}" == *"now points at otherCommit"* ]] && ! grep -q "release create" <<< "${calls}" \
    && ok "create: tag moved to another commit since check fails, no release" \
    || not_ok "create: tag moved to another commit since check fails, no release"

MODE=create STUB_TAG=error STUB_RELEASE=absent STUB_SUMS="" run_case publish
[[ ${status} -ne 0 ]] && ! grep -q "release create\|git/refs -f" <<< "${calls}" \
    && ok "create: tag lookup error fails closed" || not_ok "create: tag lookup error fails closed"

MODE=edit STUB_TAG="light:abc1234full" STUB_RELEASE=present STUB_SUMS="" run_case publish
[[ ${status} -eq 0 ]] && grep -q "release edit ${TAG}" <<< "${calls}" && ! grep -q "upload\|create" <<< "${calls}" \
    && ok "edit: only the notes change" || not_ok "edit: only the notes change"

echo "${passed} passed, ${failed} failed"
[[ ${failed} -eq 0 ]]

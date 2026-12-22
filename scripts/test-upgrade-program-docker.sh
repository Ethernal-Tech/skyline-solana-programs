#!/usr/bin/env bash
# Tests for scripts/upgrade-program-docker.sh. A stub `docker` on PATH records the
# arguments of `docker run`, so no image, daemon or network is needed.
#   scripts/test-upgrade-program-docker.sh
# `cond && ok || not_ok` is safe below: ok only echoes and always succeeds.
# shellcheck disable=SC2015
set -euo pipefail

script="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/upgrade-program-docker.sh"
work="$(mktemp -d)"
trap 'rm -rf "${work}"' EXIT

mkdir -p "${work}/bin" "${work}/aws" "${work}/with,comma"
cat > "${work}/bin/docker" <<'EOF'
#!/usr/bin/env bash
case "$1" in
    image) exit 0 ;;
    run)
        if [[ " $* " == *" --entrypoint apex-bridge "* ]]; then
            printf 'Git branch  = feat/skyline\nCommit hash = stub\nBuild time  = now\n'
        else
            printf '%s\n' "$@" > "${DOCKER_ARGV_FILE}"
        fi ;;
esac
EOF
chmod +x "${work}/bin/docker"
echo '[1]' > "${work}/admin.json"
echo '{}' > "${work}/ssm.json"
echo 'x' > "${work}/program.so"
cp "${work}/admin.json" "${work}/with,comma/admin.json"

export PATH="${work}/bin:${PATH}" DOCKER_ARGV_FILE="${work}/argv"
export AWS_ACCESS_KEY_ID=AKIASTUB AWS_SECRET_ACCESS_KEY=stub-secret

passed=0
failed=0
ok() { passed=$((passed + 1)); echo "ok   - $1"; }
not_ok() { failed=$((failed + 1)); echo "FAIL - $1"; }

# run_case ARGS...: runs the wrapper; sets status, output and argv (one docker arg per line).
run_case() {
    rm -f "${DOCKER_ARGV_FILE}"
    status=0
    output="$("${script}" "$@" 2>&1)" || status=$?
    argv="$(cat "${DOCKER_ARGV_FILE}" 2> /dev/null || true)"
}
has_line() { grep -qxF -- "$1" <<< "${argv}"; }
has_match() { grep -qE -- "$1" <<< "${argv}"; }

base=(--url https://api.devnet.solana.com --program-id P --build-path "${work}/program.so"
      --upgrade-program-version 2.0.1)

run_case "${base[@]}" --admin-key "${work}/admin.json"
[[ ${status} -eq 0 ]] && ok "key-file run succeeds" || not_ok "key-file run succeeds (${output})"
! has_match '^AWS_' && ! has_match '/work/\.aws' \
    && ok "no AWS env or ~/.aws without --key-config" || not_ok "no AWS env or ~/.aws without --key-config"
! has_line "host" && ok "remote --url uses the bridge network" || not_ok "remote --url uses the bridge network"
has_line "--admin-key" && has_line "/inputs/admin-key/admin.json" \
    && ok "key path rewritten to the read-only mount" || not_ok "key path rewritten to the read-only mount"
has_match "source=${work}/admin.json,target=/inputs/admin-key/admin.json,readonly" \
    && ok "key file mounted read-only" || not_ok "key file mounted read-only"
! grep -qF "stub-secret" <<< "${argv}" \
    && ok "AWS secret value never on the docker command line" || not_ok "AWS secret value never on the docker command line"

run_case "${base[@]}" --key-config="${work}/ssm.json" --aws-dir "${work}/aws"
[[ ${status} -eq 0 ]] && has_line "AWS_ACCESS_KEY_ID" && has_line "AWS_SECRET_ACCESS_KEY" \
    && ok "--key-config forwards AWS vars by name" || not_ok "--key-config forwards AWS vars by name (${output})"
has_match "source=${work}/aws,target=/work/.aws,readonly" \
    && ok "--key-config mounts --aws-dir read-only" || not_ok "--key-config mounts --aws-dir read-only"
has_line "host" && ok "--key-config uses host networking" || not_ok "--key-config uses host networking"
! grep -qF "stub-secret" <<< "${argv}" \
    && ok "AWS secret value not leaked with --key-config" || not_ok "AWS secret value not leaked with --key-config"

run_case --url http://127.0.0.1:8899 --admin-key "${work}/admin.json"
has_line "host" && ok "loopback --url uses host networking" || not_ok "loopback --url uses host networking"

for url in http://localhost:8899 "http://[::1]:8899" http://127.0.0.1 http://127.10.0.2:8899/path; do
    run_case --url="${url}" --admin-key "${work}/admin.json"
    has_line "host" && ok "host-local --url=${url} uses host networking" \
        || not_ok "host-local --url=${url} uses host networking"
done

for url in http://127.0.0.1@evil.example http://127.evil.example https://localhost.evil.example \
           "http://evil.example/?h=127.0.0.1"; do
    run_case --url "${url}" --admin-key "${work}/admin.json"
    ! has_line "host" && ok "remote --url ${url} stays on the bridge network" \
        || not_ok "remote --url ${url} stays on the bridge network"
done

run_case "${base[@]}" --admin-key "${work}/admin.json" --host-network
has_line "host" && ok "--host-network forces host networking" || not_ok "--host-network forces host networking"

run_case "${base[@]}" --admin-key "${work}/with,comma/admin.json"
[[ ${status} -ne 0 && -z "${argv}" && "${output}" == *"must not contain a comma"* ]] \
    && ok "comma in a key path is rejected" || not_ok "comma in a key path is rejected"

run_case "${base[@]}" --key-config "${work}/ssm.json" --aws-dir "${work}/with,comma"
[[ ${status} -ne 0 && -z "${argv}" && "${output}" == *"must not contain a comma"* ]] \
    && ok "comma in --aws-dir is rejected" || not_ok "comma in --aws-dir is rejected"

run_case "${base[@]}" --admin-key "${work}/admin.json" --aws-dir "${work}/aws"
[[ ${status} -ne 0 && -z "${argv}" && "${output}" == *"only used with --key-config"* ]] \
    && ok "--aws-dir without --key-config is rejected" || not_ok "--aws-dir without --key-config is rejected"

run_case "${base[@]}" --key-config "${work}/ssm.json" --aws-dir "${work}/aws" --no-aws-dir
[[ ${status} -ne 0 && -z "${argv}" ]] \
    && ok "--aws-dir with --no-aws-dir is rejected" || not_ok "--aws-dir with --no-aws-dir is rejected"

run_case "${base[@]}" --admin-key /nonexistent/admin.json
[[ ${status} -ne 0 && -z "${argv}" && "${output}" == *"file not found"* ]] \
    && ok "missing key file is rejected" || not_ok "missing key file is rejected"

run_case -h
has_line "--help" && ok "-h maps to --help" || not_ok "-h maps to --help"

echo "${passed} passed, ${failed} failed"
[[ ${failed} -eq 0 ]]

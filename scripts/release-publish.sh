#!/usr/bin/env bash
# Publish step of .github/workflows/release-testnet.yaml, as a script so its guards can be
# tested (scripts/test-release-publish.sh).
#
#   release-publish.sh check   -> decides create | edit and writes mode=<..> to $GITHUB_OUTPUT
#   release-publish.sh publish -> creates the tag and the release, or refreshes the notes
#
# Environment: TAG, GITHUB_SHA, GITHUB_REPOSITORY, GH_TOKEN (for gh), DIST (default: dist)
# holding skyline_program.so, skyline_program.json, SHA256SUMS.txt and notes.md.
#
# check fails when:
#   - the tag exists and resolves to another commit than GITHUB_SHA (lightweight or annotated)
#   - the tag or release lookup fails for any reason other than "not found"
#   - a release with this tag exists and its SHA256SUMS.txt differs from the rebuilt one,
#     so a published binary is never replaced (nothing proves the build is reproducible)
set -euo pipefail

: "${TAG:?}" "${GITHUB_SHA:?}" "${GITHUB_REPOSITORY:?}"
dist="${DIST:-dist}"
repo="${GITHUB_REPOSITORY}"

die() { echo "::error::$*" >&2; exit 1; }

# tag_commit: prints the commit the tag resolves to, or nothing when the tag does not exist.
tag_commit() {
    local out type sha
    if ! out="$(gh api "repos/${repo}/git/ref/tags/${TAG}" --jq '.object.type + " " + .object.sha' 2>&1)"; then
        [[ "${out}" == *"HTTP 404"* ]] && return 0
        die "looking up tag ${TAG} failed: ${out}"
    fi
    read -r type sha <<< "${out}"
    if [[ "${type}" == "tag" ]]; then
        sha="$(gh api "repos/${repo}/git/tags/${sha}" --jq '.object.sha')" \
            || die "resolving annotated tag ${TAG} failed"
    fi
    echo "${sha}"
}

# release_exists: exit 0 when the release exists, 1 when not found; dies on other errors.
release_exists() {
    local out
    if out="$(gh release view "${TAG}" --repo "${repo}" --json tagName 2>&1)"; then
        return 0
    fi
    [[ "${out}" == *"release not found"* || "${out}" == *"HTTP 404"* ]] && return 1
    die "looking up release ${TAG} failed: ${out}"
}

check() {
    local sha published
    sha="$(tag_commit)"
    if [[ -n "${sha}" && "${sha}" != "${GITHUB_SHA}" ]]; then
        die "tag ${TAG} exists and points at ${sha}, not ${GITHUB_SHA}"
    fi

    if release_exists; then
        published="$(mktemp)"
        gh release download "${TAG}" --repo "${repo}" --pattern SHA256SUMS.txt \
            --output "${published}" --clobber || die "downloading SHA256SUMS.txt of ${TAG} failed"
        if ! diff -u "${published}" "${dist}/SHA256SUMS.txt"; then
            rm -f "${published}"
            die "${TAG} is already published with different files; not replacing them"
        fi
        rm -f "${published}"
        echo "${TAG} already published with identical files; only the notes will be refreshed"
        mode=edit
    else
        mode=create
    fi
    echo "mode=${mode}" >> "${GITHUB_OUTPUT:-/dev/null}"
    echo "mode=${mode}"
}

publish() {
    case "${MODE:?}" in
        edit)
            gh release edit "${TAG}" --repo "${repo}" --notes-file "${dist}/notes.md"
            ;;
        create)
            # Checked again: a tag could have appeared on another commit since `check`.
            local sha
            sha="$(tag_commit)"
            if [[ -z "${sha}" ]]; then
                # Created explicitly (not by gh release create) so a refusal names the tag call.
                gh api -X POST "repos/${repo}/git/refs" \
                    -f "ref=refs/tags/${TAG}" -f "sha=${GITHUB_SHA}" > /dev/null \
                    || die "creating tag ${TAG} at ${GITHUB_SHA} failed"
            elif [[ "${sha}" != "${GITHUB_SHA}" ]]; then
                die "tag ${TAG} now points at ${sha}, not ${GITHUB_SHA}"
            fi
            gh release create "${TAG}" --repo "${repo}" --verify-tag \
                --title "${TAG}" --notes-file "${dist}/notes.md" --prerelease \
                "${dist}/skyline_program.so" "${dist}/skyline_program.json" "${dist}/SHA256SUMS.txt"
            ;;
        *) die "unknown MODE ${MODE}" ;;
    esac
}

case "${1:-}" in
    check) check ;;
    publish) publish ;;
    *) die "usage: $0 check|publish" ;;
esac

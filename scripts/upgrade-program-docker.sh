#!/usr/bin/env bash
# Upgrade the skyline Solana program with apex-bridge's `deploy-solana upgrade-program`,
# run entirely inside the dockerfile.upgrade image (apex-bridge feat/skyline + Agave 4.5.0
# solana CLI). Takes the same flags as the apex-bridge command, with host paths:
#
#   scripts/upgrade-program-docker.sh \
#     --url https://api.devnet.solana.com \
#     --program-id 6R9GdZEpwBFTicsZCqN7e7P4gqoKDTdiDQSceJz5pGHY \
#     --build-path ./target/deploy/skyline_program.so \
#     --upgrade-program-version 2.0.0 \
#     --admin-key ~/keys/admin.json            # or: --key-config ./aws-ssm-config.json
#     [--upgrade-authority-key ~/keys/ua.json] # default: admin key
#     [--fee-payer ~/keys/payer.json]          # default: admin key
#     [--commitment finalized] [--confirmation-timeout-seconds 120]
#
# Wrapper-only options (not passed to apex-bridge):
#   --image NAME      image to run (default: $SKYLINE_UPGRADE_IMAGE or skyline-upgrade:latest)
#   --build           (re)build the image from dockerfile.upgrade before running, picking up
#                     the latest apex-bridge feat/skyline commit. Without it an existing image
#                     is reused as is; the apex-bridge commit it holds is printed on every run.
#   --aws-dir DIR     AWS config dir to mount read-only with --key-config (default: ~/.aws)
#   --no-aws-dir      do not mount any AWS config dir
#
# AWS (--key-config with "type": "aws-ssm"): the admin key is read from SSM Parameter Store
# at <extra.ssm-parameter-path>/<name>/other_solana_admin. AWS credentials are passed to the
# container only when --key-config is given: the AWS_* variables listed below, if set in this
# shell, are forwarded by name (values never appear on the docker command line), ~/.aws is
# mounted read-only (pick a profile with AWS_PROFILE), and host networking lets an EC2
# instance role (IMDS) work. Not supported inside the image: credential_process and other
# helpers that need a program from the host, and *_FILE variables pointing at host paths.
#
# Supported setup: Linux with a rootful Docker daemon. The container runs as the calling
# uid so 0600 keypair files stay readable; rootless Docker or Podman remap that uid, and
# Docker Desktop has no real host networking.
set -euo pipefail

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_dir="$(cd "${script_dir}/.." && pwd)"

image="${SKYLINE_UPGRADE_IMAGE:-skyline-upgrade:latest}"
build_image=false
aws_dir="${HOME}/.aws"
aws_dir_explicit=false
mount_aws=true

# Flags of `apex-bridge deploy-solana upgrade-program` whose value is a host file.
file_flags=" build-path admin-key key-config fee-payer upgrade-authority-key "

docker_args=()
cmd_args=()
using_key_config=false

die() { echo "error: $*" >&2; exit 1; }

# mount_file FLAG HOSTPATH: bind-mounts HOSTPATH read-only under /inputs/FLAG/ and
# appends the in-container path to cmd_args.
mount_file() {
    local flag="$1" host_path="$2"
    [[ -n "${host_path}" ]] || die "--${flag} needs a value"
    host_path="${host_path/#\~/${HOME}}"
    [[ -f "${host_path}" ]] || die "--${flag}: file not found: ${host_path}"
    [[ -r "${host_path}" ]] || die "--${flag}: file not readable: ${host_path}"
    host_path="$(cd "$(dirname "${host_path}")" && pwd)/$(basename "${host_path}")"
    # --mount takes comma-separated options; a comma in the path would inject one.
    [[ "${host_path}" != *,* ]] || die "--${flag}: path must not contain a comma: ${host_path}"
    local container_path
    container_path="/inputs/${flag}/$(basename "${host_path}")"
    docker_args+=(--mount "type=bind,source=${host_path},target=${container_path},readonly")
    cmd_args+=("--${flag}" "${container_path}")
}

while [[ $# -gt 0 ]]; do
    arg="$1"; shift
    case "${arg}" in
        --image)       [[ $# -gt 0 ]] || die "--image needs a value"; image="$1"; shift ;;
        --image=*)     image="${arg#*=}" ;;
        --build)       build_image=true ;;
        --aws-dir)     [[ $# -gt 0 ]] || die "--aws-dir needs a value"; aws_dir="$1"; aws_dir_explicit=true; shift ;;
        --aws-dir=*)   aws_dir="${arg#*=}"; aws_dir_explicit=true ;;
        --no-aws-dir)  mount_aws=false ;;
        -h)            cmd_args+=("--help") ;;
        --*=*)
            name="${arg%%=*}"; name="${name#--}"; value="${arg#*=}"
            [[ "${name}" == "key-config" ]] && using_key_config=true
            if [[ "${file_flags}" == *" ${name} "* ]]; then mount_file "${name}" "${value}"
            else cmd_args+=("${arg}"); fi
            ;;
        --*)
            name="${arg#--}"
            [[ "${name}" == "key-config" ]] && using_key_config=true
            if [[ "${file_flags}" == *" ${name} "* ]]; then
                [[ $# -gt 0 ]] || die "${arg} needs a value"
                mount_file "${name}" "$1"; shift
            elif [[ $# -gt 0 && "$1" != --* ]]; then
                cmd_args+=("${arg}" "$1"); shift
            else
                cmd_args+=("${arg}")
            fi
            ;;
        *) die "unexpected argument: ${arg}" ;;
    esac
done

if ${aws_dir_explicit} && ! ${using_key_config}; then
    die "--aws-dir is only used with --key-config"
fi

command -v docker > /dev/null || die "docker is not installed"

if ${build_image} || ! docker image inspect "${image}" > /dev/null 2>&1; then
    echo ">>> building ${image} from dockerfile.upgrade" >&2
    # The image is built from git and the network only; an empty context keeps the repo
    # (and anything else in it) from being sent to the daemon.
    empty_ctx="$(mktemp -d)"
    build_status=0
    docker build -f "${repo_dir}/dockerfile.upgrade" -t "${image}" "${empty_ctx}" || build_status=$?
    rmdir "${empty_ctx}"
    [[ ${build_status} -eq 0 ]] || die "docker build failed (exit ${build_status})"
fi

echo ">>> ${image}: $(docker run --rm --entrypoint apex-bridge "${image}" version 2>/dev/null \
    | awk -F' *= *' '/Git branch|Commit hash|Build time/ {printf "%s=%s  ", $1, $2}')" >&2

# Run as the calling user so 0600 keypair files stay readable; HOME is a tmpfs since that
# uid has no home in the image. The root filesystem is read-only.
docker_args+=(
    --rm --init
    --network host
    --user "$(id -u):$(id -g)"
    --read-only
    --tmpfs /tmp:mode=1777
    --tmpfs /work:mode=1777
    -e HOME=/work
    -w /work
)
[[ -t 0 && -t 1 ]] && docker_args+=(-it)

# AWS credentials reach the container only when the admin key comes from a secrets manager.
if ${using_key_config}; then
    for var in AWS_ACCESS_KEY_ID AWS_SECRET_ACCESS_KEY AWS_SESSION_TOKEN AWS_REGION \
               AWS_DEFAULT_REGION AWS_PROFILE AWS_SDK_LOAD_CONFIG AWS_ENDPOINT_URL \
               AWS_ROLE_ARN AWS_ROLE_SESSION_NAME AWS_EC2_METADATA_DISABLED; do
        [[ -n "${!var:-}" ]] && docker_args+=(-e "${var}")
    done

    if ${mount_aws}; then
        aws_dir="${aws_dir/#\~/${HOME}}"
        if [[ -d "${aws_dir}" ]]; then
            docker_args+=(--mount "type=bind,source=$(cd "${aws_dir}" && pwd),target=/work/.aws,readonly")
        elif ${aws_dir_explicit}; then
            die "--aws-dir: directory not found: ${aws_dir}"
        fi
    fi

    echo ">>> admin key from secrets manager config (AWS: env vars, ${aws_dir} or instance role)" >&2
fi

exec docker run "${docker_args[@]}" "${image}" "${cmd_args[@]}"

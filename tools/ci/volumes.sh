own_volumes() {
  local image="$1"
  shift
  local mounts=() dirs=() volume
  for volume in "$@"; do
    mounts+=(-v "$volume")
    dirs+=("${volume#*:}")
  done
  docker run --rm --user root --entrypoint bash "${mounts[@]}" "$image" -c '
    if [ -n "$(find "$@" -xdev ! -user snob -print -quit)" ]; then
      echo "tools/ci: files not owned by the user snob are in $*" \
        "(an earlier run as root); handing them to it" >&2
      chown -R snob:snob "$@"
    fi' own "${dirs[@]}"
}

browser_options() {
  local root="$1"
  printf '%s\n' --security-opt "seccomp=$root/packaging/docker/seccomp.json" --shm-size=1g
}

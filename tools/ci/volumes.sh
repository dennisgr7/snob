# Sourced by run.sh and run-desktop.sh: what both hand `docker run`.
#
# **The image runs as the user `snob`** (Dockerfile), and a volume an
# earlier run as root wrote to holds files that user cannot replace, which
# cargo reports as "Permission denied" and nothing else. So before each run
# the volumes are looked through as root (about 3 s for both of run.sh's,
# warm) and, when anything in them is not the user's, handed to it once.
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

# What the browser tests need of the container, measured with bookworm's
# Chromium on Docker Desktop's engine 29.9: Docker's default seccomp profile
# refuses the user namespaces Chromium builds its sandbox from ("No usable
# sandbox!"), and the setuid sandbox of `chromium-sandbox` aborts in a
# container. So the profile is packaging/docker/seccomp.json, the one the
# image asks for too: Docker's default (moby/profiles'
# seccomp/default.json at 9ee3204, 2026-11-10) and one rule more, before
# `reboot`'s: `clone`, `unshare` and `setns` with any flags. With it, as the
# image's user, Chromium starts sandboxed (`--headless --dump-dom`) where
# the default refuses it, and it is the sandbox turned on rather than off
# (snob never turns it off). Everything else the default refuses stays
# refused for the build scripts and proc-macros that run here. And Chromium
# keeps its shared memory in /dev/shm, 64 MB in a container unless told.
browser_options() {
  local root="$1"
  printf '%s\n' --security-opt "seccomp=$root/packaging/docker/seccomp.json" --shm-size=1g
}

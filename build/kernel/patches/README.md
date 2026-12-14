# srcOS kernel patch set
#
# `build/build.sh kernel` applies every `*.patch` in this directory to the
# upstream Linux tree (sorted by name, `patch -p1`). Keeping the set empty is a
# valid state: srcOS's userland-level design (ADR-0001) means the shipping
# kernel is close to upstream.
#
# A patch belongs here only if it cannot live upstream and cannot be
# implemented in userland. Candidates, in the order they would be attempted:
#
#   1. srcOS boot identity: expose the chosen ABI personality of PID 1 through
#      /proc (read by `srcos-runtime doctor` and fastfetch). Small, but useful.
#   2. Binder fixes needed by the shipping Waydroid image, if and only if the
#      stock kernel's binderfs is insufficient.
#
# Do NOT add branding-only changes (logos, strings) here; those belong in the
# initramfs and in branding/fastfetch.
#
# Naming: NNNN-short-description.patch, e.g. 0001-procfs-srcos-personality.patch.

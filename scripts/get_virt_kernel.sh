#!/bin/bash
# Download Alpine linux-virt kernel and matching virtio_blk module.
# Must run in a Linux environment.
set -e

WORKDIR="$HOME/initramfs-build"
INITRAMFS_DIR="$WORKDIR/initramfs"
OUTPUT="$WORKDIR/initramfs.cpio.gz"
KERNEL_OUTPUT="$WORKDIR/vmlinuz-virt"

rm -rf "$WORKDIR"
mkdir -p "$WORKDIR"
cd "$WORKDIR"

# Find the latest Alpine virt kernel version
echo "Fetching Alpine package index..."
wget -q "https://dl-cdn.alpinelinux.org/alpine/v3.21/main/x86_64/APKINDEX.tar.gz" -O APKINDEX.tar.gz
tar xzf APKINDEX.tar.gz APKINDEX

KVER_FULL=$(grep -A1 "^P:linux-virt$" APKINDEX | grep "^V:" | head -1 | cut -d: -f2)
echo "Latest linux-virt version: $KVER_FULL"

# Extract kernel version string (e.g., 6.12.80-r0 -> 6.12.80-0-virt)
KVER_BASE=$(echo "$KVER_FULL" | sed 's/-r[0-9]*//')
KVER="${KVER_BASE}-0-virt"
echo "Module path version: $KVER"

# Download the virt kernel package
echo "Downloading linux-virt kernel..."
wget -q "https://dl-cdn.alpinelinux.org/alpine/v3.21/main/x86_64/linux-virt-${KVER_FULL}.apk" -O linux-virt.apk

# Extract vmlinuz
mkdir -p kernel-extract
cd kernel-extract
tar xzf ../linux-virt.apk 2>/dev/null || true
if [ -f boot/vmlinuz-virt ]; then
    cp boot/vmlinuz-virt "$KERNEL_OUTPUT"
    echo "Kernel extracted: $(ls -lh "$KERNEL_OUTPUT" | awk '{print $5}')"
else
    echo "ERROR: vmlinuz-virt not found in kernel package"
    find . -name "vmlinuz*" 2>/dev/null
    exit 1
fi
cd "$WORKDIR"

# Find virtio_blk module (virtio, virtio_ring, virtio_mmio are built-in in virt kernel)
MODBASE="kernel-extract/lib/modules/$KVER"
echo "Looking for modules in: $MODBASE"
if [ ! -d "$MODBASE" ]; then
    echo "Module directory not found. Available:"
    find kernel-extract/lib/modules -maxdepth 1 -type d 2>/dev/null || true
    MODBASE=$(find kernel-extract/lib/modules -maxdepth 1 -type d | grep -v "^kernel-extract/lib/modules$" | head -1)
    echo "Using: $MODBASE"
fi

# Build initramfs directory tree
echo "Building initramfs..."
mkdir -p "$INITRAMFS_DIR"/{bin,dev,lib/modules,proc,sys,mnt/root,sbin}

# Copy virtio_blk module (virtio core + mmio are built-in)
src="$MODBASE/kernel/drivers/block/virtio_blk.ko"
if [ -f "${src}.gz" ]; then
    gunzip -c "${src}.gz" > "$INITRAMFS_DIR/lib/modules/virtio_blk.ko"
    echo "  Extracted: virtio_blk.ko (from .gz)"
elif [ -f "$src" ]; then
    cp "$src" "$INITRAMFS_DIR/lib/modules/virtio_blk.ko"
    echo "  Copied: virtio_blk.ko"
else
    echo "  WARNING: virtio_blk.ko not found"
    find "$MODBASE" -name "virtio_blk*" 2>/dev/null
fi

# Get 9p filesystem modules (dependency order: netfs -> 9pnet -> 9pnet_virtio -> 9p)
for mod_path in \
    "kernel/fs/netfs/netfs.ko" \
    "kernel/net/9p/9pnet.ko" \
    "kernel/net/9p/9pnet_virtio.ko" \
    "kernel/fs/9p/9p.ko"; do
    mod_name=$(basename "$mod_path" .ko)
    src="$MODBASE/$mod_path"
    if [ -f "${src}.gz" ]; then
        gunzip -c "${src}.gz" > "$INITRAMFS_DIR/lib/modules/${mod_name}.ko"
        echo "  Extracted: ${mod_name}.ko (from .gz)"
    elif [ -f "$src" ]; then
        cp "$src" "$INITRAMFS_DIR/lib/modules/${mod_name}.ko"
        echo "  Copied: ${mod_name}.ko"
    fi
done

# Also get ext4 and its dependencies just in case
for mod_path in \
    "kernel/fs/ext4/ext4.ko" \
    "kernel/fs/jbd2/jbd2.ko" \
    "kernel/lib/crc16.ko" \
    "kernel/crypto/crc32c_generic.ko" \
    "kernel/fs/mbcache.ko"; do
    mod_name=$(basename "$mod_path" .ko)
    src="$MODBASE/$mod_path"
    if [ -f "${src}.gz" ]; then
        gunzip -c "${src}.gz" > "$INITRAMFS_DIR/lib/modules/${mod_name}.ko"
        echo "  Extracted: ${mod_name}.ko (from .gz)"
    elif [ -f "$src" ]; then
        cp "$src" "$INITRAMFS_DIR/lib/modules/${mod_name}.ko"
        echo "  Copied: ${mod_name}.ko"
    fi
done

cd "$WORKDIR"
echo "Modules collected:"
ls -lh "$INITRAMFS_DIR/lib/modules/"

# Download busybox static x86_64
echo "Downloading busybox static x86_64..."
wget -q "https://busybox.net/downloads/binaries/1.35.0-x86_64-linux-musl/busybox" -O "$INITRAMFS_DIR/bin/busybox"
chmod +x "$INITRAMFS_DIR/bin/busybox"

# Create symlinks
cd "$INITRAMFS_DIR/bin"
for cmd in sh mount umount insmod mkdir cat echo sleep switch_root ls dmesg; do
    ln -sf busybox "$cmd"
done
cd "$WORKDIR"

# Create init script
# With linux-virt: virtio_mmio is built-in + CMDLINE_DEVICES=y
# So the kernel already registered the MMIO device from cmdline params.
# We only need to load virtio_blk.ko (the block device driver).
cat > "$INITRAMFS_DIR/init" << 'INITEOF'
#!/bin/sh
echo "[initramfs] Starting..."

/bin/mount -t proc proc /proc
/bin/mount -t sysfs sysfs /sys
/bin/mount -t devtmpfs devtmpfs /dev

echo "[initramfs] Kernel cmdline:"
/bin/cat /proc/cmdline

echo "[initramfs] Loading virtio_blk module..."
/bin/insmod /lib/modules/virtio_blk.ko && echo "[initramfs] loaded virtio_blk.ko"

echo "[initramfs] Loading 9p filesystem modules..."
/bin/insmod /lib/modules/netfs.ko 2>/dev/null && echo "[initramfs] loaded netfs.ko"
/bin/insmod /lib/modules/9pnet.ko 2>/dev/null && echo "[initramfs] loaded 9pnet.ko"
/bin/insmod /lib/modules/9pnet_virtio.ko 2>/dev/null && echo "[initramfs] loaded 9pnet_virtio.ko"
/bin/insmod /lib/modules/9p.ko 2>/dev/null && echo "[initramfs] loaded 9p.ko"

# Mount 9p share if available
/bin/mkdir -p /mnt/share
/bin/mount -t 9p -o trans=virtio,version=9p2000.L hostshare /mnt/share 2>/dev/null \
    && echo "[initramfs] 9p share mounted at /mnt/share" \
    || echo "[initramfs] No 9p share available (expected if not configured)"

echo "[initramfs] Block devices:"
/bin/ls /dev/vd* 2>/dev/null || echo "  No vd* devices found"

# Parse root= from cmdline
ROOT_DEV=""
for param in $(/bin/cat /proc/cmdline); do
    case "$param" in
        root=*) ROOT_DEV="${param#root=}" ;;
    esac
done

if [ -z "$ROOT_DEV" ]; then
    echo "[initramfs] ERROR: No root= found"
    echo "[initramfs] Dropping to shell..."
    exec /bin/sh
fi

echo "[initramfs] Mounting root: $ROOT_DEV"
/bin/mount "$ROOT_DEV" /mnt/root

if [ $? -ne 0 ]; then
    echo "[initramfs] ext4 mount failed, trying with module..."
    /bin/insmod /lib/modules/jbd2.ko 2>/dev/null
    /bin/insmod /lib/modules/mbcache.ko 2>/dev/null
    /bin/insmod /lib/modules/crc16.ko 2>/dev/null
    /bin/insmod /lib/modules/crc32c_generic.ko 2>/dev/null
    /bin/insmod /lib/modules/ext4.ko 2>/dev/null
    /bin/mount -t ext4 "$ROOT_DEV" /mnt/root
    if [ $? -ne 0 ]; then
        echo "[initramfs] ERROR: mount failed"
        echo "[initramfs] Available block devices:"
        /bin/ls -la /dev/vd* 2>/dev/null || echo "  No vd* found"
        echo "[initramfs] /dev contents:"
        /bin/ls /dev/ 2>/dev/null
        echo "[initramfs] dmesg tail:"
        /bin/dmesg | tail -20
        echo "[initramfs] Dropping to shell..."
        exec /bin/sh
    fi
fi

echo "[initramfs] Root mounted, switching..."
/bin/umount /proc 2>/dev/null
/bin/umount /sys 2>/dev/null

exec /bin/switch_root /mnt/root /init
INITEOF
chmod +x "$INITRAMFS_DIR/init"

# Create cpio archive
echo "Creating initramfs cpio..."
cd "$INITRAMFS_DIR"
find . | cpio -o -H newc 2>/dev/null | gzip > "$OUTPUT"

echo ""
echo "=== Done ==="
echo "Kernel:    $KERNEL_OUTPUT ($(ls -lh "$KERNEL_OUTPUT" | awk '{print $5}'))"
echo "Initramfs: $OUTPUT ($(ls -lh "$OUTPUT" | awk '{print $5}'))"

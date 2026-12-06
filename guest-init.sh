#!/bin/busybox sh
set -eu
bb=/bin/busybox
$bb mkdir -p /dev /proc /sys /data
$bb mount -t devtmpfs devtmpfs /dev
$bb mount -t proc proc /proc
$bb mount -t sysfs sysfs /sys
$bb mkdir -p /dev/pts /etc
$bb mount -t devpts devpts /dev/pts
$bb insmod /e1000.ko
$bb ip link set lo up
$bb ip link set eth0 up
$bb ip addr add 10.0.2.15/24 dev eth0
$bb ip route add default via 10.0.2.2
printf 'nameserver 10.0.2.3\n' >/etc/resolv.conf
for attempt in 1 2 3 4 5; do
    [ -b /dev/vda ] && break
    $bb sleep 1
done
$bb mount -t ext4 /dev/vda /data
$bb mkdir -p /data/mpl_db
case " $($bb cat /proc/cmdline) " in
    *" amdl_mode=login "*)
        account_file=/sys/firmware/qemu_fw_cfg/by_name/opt/amdl/apple-account/raw
        if $bb insmod /qemu_fw_cfg.ko 2>/dev/null && [ -r "$account_file" ] &&
           IFS= read -r account < "$account_file" && [ -n "$account" ]; then
            printf '\n已使用预设的 Apple Music 账号。\n'
        else
            printf '\nApple Music 账号: '
            IFS= read -r account
        fi
        printf 'Apple Music 密码: '
        $bb stty -echo
        IFS= read -r password || password=
        $bb stty echo
        printf '\n'
        if [ -n "$account" ] && [ -n "$password" ]; then
            status=0
            /system/bin/lite --base-dir /data --login "$account:$password" || status=$?
            printf 'Apple Music 登录程序已退出（%s）。\n' "$status"
        else
            printf '未输入完整的登录信息。\n'
        fi
        unset password account
        $bb sync
        $bb poweroff -f
        ;;
    *)
        # The desktop supervisor requests shutdown over the second serial port.
        # Stop the writer and flush the existing session disk in the guest.
        /system/bin/lite --base-dir /data --host 0.0.0.0 --port 8080 &
        lite_pid=$!
        shutdown_guest() {
            trap '' USR1
            kill -TERM "$lite_pid" 2>/dev/null || :
            for attempt in 1 2 3; do
                kill -0 "$lite_pid" 2>/dev/null || break
                $bb sleep 1
            done
            kill -KILL "$lite_pid" 2>/dev/null || :
            wait "$lite_pid" 2>/dev/null || :
            $bb sync
            $bb umount /data || :
            $bb poweroff -f
        }
        trap shutdown_guest USR1
        if $bb stty -F /dev/ttyS1 raw -echo 2>/dev/null; then
            (
                IFS= read -r request < /dev/ttyS1 || exit 0
                [ "$request" = shutdown ] && kill -USR1 1
            ) &
        fi
        wait "$lite_pid" || :
        shutdown_guest
        ;;
esac

#!/usr/bin/env bash
set -euo pipefail

state_device=${1:?state partition device is required}
target_label=${2:?target ESP label is required}
parent=$(lsblk -no PKNAME "$state_device")
disk="/dev/$parent"

if [[ ! -b "$disk" ]]; then
  echo "cannot find parent disk for state partition: $state_device" >&2
  exit 1
fi

esp_type=$(sfdisk --part-type "$disk" 1)
if [[ "${esp_type,,}" != c12a7328-f81f-11d2-ba4b-00a0c93ec93b ]]; then
  echo "partition 1 on $disk is not an EFI system partition" >&2
  exit 1
fi

esp_label=$(sfdisk --part-label "$disk" 1)
case "$esp_label" in
  "$target_label") : ;;
  ESP)
    sfdisk --part-label "$disk" 1 "$target_label"
    udevadm settle
    ;;
  *)
    echo "unexpected ESP PARTLABEL '$esp_label' on $disk" >&2
    exit 1
    ;;
esac

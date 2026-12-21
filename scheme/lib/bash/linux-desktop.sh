# Appended to linux-6.12.121.sh for the desktop kernel's configuration
# (Phase 25): the server kernel's (LINUX_CONFIG) plus what desktops need,
# as loadable modules (installed with the kernel, bash/linux-modules.sh):
#   graphics   AMD (amdgpu, with its display core) and Intel (i915);
#              the text console on DRM devices (fbdev emulation), where
#              greetd's greeter asks for logins (Phase 27)
#   Wi-Fi      cfg80211 and mac80211; Intel (iwlwifi), MediaTek (mt7921)
#              and Realtek (rtw88, rtw89) adapters
#   Bluetooth  USB adapters (Intel, MediaTek and Realtek)
#   sound      HDA codecs (Realtek, HDMI, generic) and USB audio
#   input      joysticks, game controllers, USB serial (cdc-acm)
#   other      USB webcams (UVC), FUSE, exFAT and NTFS
# Drivers for storage and the first network stay built in, so the
# initramfs needs no modules.

src_configure() {
    cp "${LINUX_CONFIG}/share/linux/config" .config
    chmod u+w .config
    cat >> .config <<'FRAGMENT'
CONFIG_DRM_FBDEV_EMULATION=y
CONFIG_FRAMEBUFFER_CONSOLE=y
CONFIG_DRM_AMDGPU=m
CONFIG_DRM_AMD_DC=y
CONFIG_DRM_I915=m
CONFIG_CFG80211=m
CONFIG_MAC80211=m
CONFIG_IWLWIFI=m
CONFIG_IWLMVM=m
CONFIG_IWLDVM=m
CONFIG_MT7921E=m
CONFIG_RTW88=m
CONFIG_RTW88_8822CE=m
CONFIG_RTW89=m
CONFIG_RTW89_8852AE=m
CONFIG_BT=m
CONFIG_BT_HCIBTUSB=m
CONFIG_BT_HCIBTUSB_MTK=y
CONFIG_BT_INTEL=m
CONFIG_BT_RTL=m
CONFIG_USB_ACM=m
CONFIG_SND_HDA_INTEL=m
CONFIG_SND_HDA_CODEC_REALTEK=m
CONFIG_SND_HDA_CODEC_HDMI=m
CONFIG_SND_HDA_GENERIC=m
CONFIG_SND_USB_AUDIO=m
CONFIG_INPUT_JOYDEV=m
CONFIG_JOYSTICK_XPAD=m
CONFIG_HID_STEAM=m
CONFIG_MEDIA_SUPPORT=m
CONFIG_MEDIA_USB_SUPPORT=y
CONFIG_MEDIA_CAMERA_SUPPORT=y
CONFIG_VIDEO_DEV=m
CONFIG_USB_VIDEO_CLASS=m
CONFIG_FUSE_FS=m
CONFIG_EXFAT_FS=m
CONFIG_NTFS3_FS=m
FRAGMENT
    linux_make olddefconfig
    for option in CONFIG_MODULES CONFIG_DRM_FBDEV_EMULATION CONFIG_FRAMEBUFFER_CONSOLE CONFIG_DRM_AMD_DC CONFIG_BT_HCIBTUSB_MTK CONFIG_MEDIA_USB_SUPPORT; do
        grep -qx "${option}=y" .config || { echo "${option} is not set" >&2; exit 1; }
    done
    for option in CONFIG_DRM_AMDGPU CONFIG_DRM_I915 CONFIG_CFG80211 CONFIG_MAC80211 CONFIG_IWLWIFI \
                  CONFIG_IWLMVM CONFIG_MT7921E CONFIG_RTW88 CONFIG_RTW89 CONFIG_BT CONFIG_BT_HCIBTUSB \
                  CONFIG_USB_ACM CONFIG_SND_HDA_INTEL CONFIG_SND_HDA_CODEC_REALTEK CONFIG_SND_HDA_CODEC_HDMI \
                  CONFIG_SND_USB_AUDIO CONFIG_JOYSTICK_XPAD CONFIG_HID_STEAM CONFIG_USB_VIDEO_CLASS \
                  CONFIG_FUSE_FS CONFIG_EXFAT_FS CONFIG_NTFS3_FS; do
        grep -qx "${option}=m" .config || { echo "${option} is not a module" >&2; exit 1; }
    done
}

src_compile() {
    :
}

src_install() {
    mkdir -p "${PREFIX}/share/linux"
    cp .config "${PREFIX}/share/linux/config"
}

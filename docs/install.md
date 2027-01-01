# Installing Kammil

You need a 64-bit PC (x86-64 or ARM; no ARM package for Arch Linux) and [niri](https://github.com/YaLTeR/niri). Kammil
is an input method, and only one can run at a time: turn off fcitx5 and IBus.

1. [Install the package](#1-the-package) for your distro
2. [Install llama.cpp](#2-llamacpp), which runs the AI on your computer. Skip
   this if you only want a cloud service.
3. [Start it and get a model](#3-start)

On [NixOS](#nixos), one option does the first two steps and starts it.

## 1. The package

| Distro | Package |
|---|---|
| Debian 13 | `debian-13` |
| Ubuntu 26.04 or newer | `ubuntu-26.04` |
| Fedora 43, 44 | `fedora-43`, `fedora-44` |
| openSUSE Tumbleweed | `opensuse-tumbleweed` |
| Arch Linux | `arch` |

Older versions, such as Ubuntu 24.04 and Debian 12, have a libadwaita that is too
old (1.7 is needed).

Download it from the [releases](https://github.com/abdulrahman1s/kammil/releases)
page, or with the [GitHub CLI](https://cli.github.com) as below.

**Debian and Ubuntu**

```sh
gh release download -R abdulrahman1s/kammil -p "*debian-13-$(uname -m)*"   # or "*ubuntu-26.04-$(uname -m)*"
sudo apt install ./kammil-*.deb
```

**Fedora**

```sh
gh release download -R abdulrahman1s/kammil -p "*fedora-$(rpm -E %fedora)-$(uname -m)*"
sudo dnf install ./kammil-*.rpm
```

**openSUSE Tumbleweed**

```sh
gh release download -R abdulrahman1s/kammil -p "*opensuse*$(uname -m)*"
sudo zypper install --allow-unsigned-rpm ./kammil-*.rpm
```

**Arch Linux**

```sh
gh release download -R abdulrahman1s/kammil -p '*arch*'
sudo pacman -U kammil-*.pkg.tar.zst
```

To check a download, get `SHA256SUMS` too (`-p SHA256SUMS`) and run
`sha256sum -c --ignore-missing SHA256SUMS`.

For correcting typing mistakes, Kammil uses the Hunspell dictionaries of your
system: US English, Arabic, and the language you have set. The packages recommend
the English one. On Arch, install `hunspell-en_us`.

## 2. llama.cpp

Its own builds run on every distro here and use any graphics card with Vulkan.

```sh
mkdir -p ~/.local/share/llama.cpp ~/.local/bin
curl -fL https://github.com/ggml-org/llama.cpp/releases/download/b13804/llama-b13804-bin-ubuntu-vulkan-x64.tar.gz |   # on ARM: -arm64 instead of -x64
  tar -xz -C ~/.local/share/llama.cpp --strip-components=1
ln -sf ~/.local/share/llama.cpp/llama-server ~/.local/bin/
~/.local/bin/llama-server --list-devices
```

The last command should name your graphics card. If it does not, install the
Vulkan loader and driver:

| Distro | Loader | Driver for AMD and Intel |
|---|---|---|
| Debian, Ubuntu | `libvulkan1 libgomp1` | `mesa-vulkan-drivers` |
| Fedora | `vulkan-loader libgomp` | `mesa-vulkan-drivers` |
| openSUSE | `libvulkan1 libgomp1` | `libvulkan_radeon` or `libvulkan_intel` |
| Arch | `vulkan-icd-loader` | `vulkan-radeon` or `vulkan-intel` |

For NVIDIA, the driver from NVIDIA includes it. If `llama-server` is somewhere
else, enter its path on the Setup page.

## 3. Start

```sh
systemctl --user enable --now kammil
kammil-app
```

Open the **Models** page and press **Download** on the one recommended for your
computer. You can pause it, or close the window and go on another day. When it is
ready, type in any text field.

The service starts with your session if niri was started by a login screen or with
`niri-session`. Otherwise, start it from the niri config:

```kdl
spawn-at-startup "kammil-daemon"
```

API keys and the typing history need a keyring, such as `gnome-keyring`.

## Chromium and Brave

Hints work without this. To let them fit what the page shows, such as the message
you are answering, switch on **General → Text around the field** in Kammil. Then
choose one of two ways.

**With the extension**, which also works for a browser in a sandbox that may reach
local programs:

1. Open `chrome://extensions` and switch on **Developer mode**.
2. Press **Load unpacked** and choose `/usr/share/kammil/browser`, or on NixOS
   `/run/current-system/sw/share/kammil/browser`.

It sends the visible text before the field you write in, up to 1200 characters,
to Kammil on your computer and nowhere else. It leaves out passwords and other
fields.

**With a flag**, and no extension: quit the browser and start it with
`--force-renderer-accessibility=complete`. Pages can get a little slower, and
other programs of yours can then read them too, as a screen reader does.

## NixOS

```nix
{
  inputs.kammil.url = "github:abdulrahman1s/kammil";

  outputs = { nixpkgs, kammil, ... }: {
    nixosConfigurations.my-pc = nixpkgs.lib.nixosSystem {
      modules = [
        ./configuration.nix
        kammil.nixosModules.default
        { services.kammil.enable = true; }
      ];
    };
  };
}
```

After `nixos-rebuild switch`, log in again or run
`systemctl --user start kammil`, then open Kammil and download a model.

| Option | Default | |
|---|---|---|
| `services.kammil.enable` | `false` | |
| `services.kammil.llama` | `pkgs.llama-cpp-vulkan` | another llama.cpp, or `null` for cloud services only |
| `services.kammil.dictionaries` | `[ pkgs.hunspellDicts.en_US ]` | Hunspell dictionaries |
| `services.kammil.package` | from this flake | |

If your home folder is wiped at boot, keep `~/.config/kammil` (settings) and
`~/.local/share/kammil` (model, statistics, history).

## If there are no hints

- `kammil-app` shows on the Setup page what is wrong.
- `journalctl --user -u kammil` has the details. What you type is never in it.
- "another input method is already running": quit fcitx5 or IBus, then
  `systemctl --user restart kammil`.
- Some apps [cannot work](../README.md#where-it-works). Try GNOME Text Editor.

## Update and remove

To update, download and install the new package as above, then run
`systemctl --user restart kammil`.

To remove it, run `systemctl --user disable --now kammil` and remove the package
`kammil`. Your settings, model and history stay in `~/.config/kammil` and
`~/.local/share/kammil` until you delete them.

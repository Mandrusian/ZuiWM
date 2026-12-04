FROM rust:trixie
RUN apt-get update && apt-get install -y --no-install-recommends xvfb xauth xinit x11-utils x11-xserver-utils xterm xdotool dbus dbus-x11 libnotify-bin fonts-dejavu fonts-inter papirus-icon-theme imagemagick x11-apps procps
ENV CARGO_TARGET_DIR=/src/target/linux CARGO_HOME=/src/target/cargo-home
ENV PATH=/usr/local/cargo/bin:$PATH

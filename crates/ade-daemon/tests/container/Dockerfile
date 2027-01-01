# A computer with Ubuntu, its own systemd and its own SSH server, for scripts/check-install.sh.
FROM ubuntu:24.04
RUN apt-get update && apt-get install --yes --no-install-recommends \
      systemd systemd-sysv dbus dbus-user-session libpam-systemd polkitd openssh-server git procps socat \
    && rm -rf /var/lib/apt/lists/*
# No password, and a key that the script brings.
RUN useradd --create-home --shell /bin/bash --password '*' ade \
    && install -d -m 700 -o ade -g ade /home/ade/.ssh
COPY carrier.service /etc/systemd/system/carrier.service
RUN systemctl disable ssh.socket && systemctl enable ssh.service carrier.service
STOPSIGNAL SIGRTMIN+3
CMD ["/sbin/init"]

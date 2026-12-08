// Matrix servers whose public rooms are worth a look, offered in Find channels. Checked in
// December 2026: each one hands out its room list (the room counts are from then).

export interface MatrixServer { name: string; about: string; rooms: number }

export const MATRIX_SERVERS: MatrixServer[] = [
  { name: "matrix.org", about: /* i18n */ "Matrix itself, the biggest server", rooms: 93 },
  { name: "mozilla.org", about: /* i18n */ "Mozilla: Firefox, Thunderbird and more", rooms: 1200 },
  { name: "tchncs.de", about: /* i18n */ "a big public server, rooms from everywhere", rooms: 1577 },
  { name: "gnome.org", about: /* i18n */ "GNOME desktop and apps", rooms: 174 },
  { name: "fedoraproject.org", about: /* i18n */ "Fedora Linux", rooms: 125 },
  { name: "opensuse.org", about: /* i18n */ "openSUSE Linux", rooms: 99 },
  { name: "archlinux.org", about: /* i18n */ "Arch Linux", rooms: 4 },
  { name: "grapheneos.org", about: /* i18n */ "GrapheneOS, the private Android", rooms: 9 },
  { name: "4d2.org", about: /* i18n */ "a small community server", rooms: 22 },
];

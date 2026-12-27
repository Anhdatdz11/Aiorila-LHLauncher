import defaultKeyArt from "@/assets/keyart-default.webp";
import overfieldTile from "@/assets/game-tile-overfield.webp";
import overfieldLogo from "@/assets/logo-overfield.webp";
import avatar01 from "@/assets/avatars/avatar-01.webp";
import avatar02 from "@/assets/avatars/avatar-02.webp";
import avatar03 from "@/assets/avatars/avatar-03.webp";
import avatar04 from "@/assets/avatars/avatar-04.webp";
import avatar05 from "@/assets/avatars/avatar-05.webp";
import avatar06 from "@/assets/avatars/avatar-06.webp";
import avatar07 from "@/assets/avatars/avatar-07.webp";
import avatar08 from "@/assets/avatars/avatar-08.webp";

export { defaultKeyArt, overfieldLogo, overfieldTile };

export interface AvatarOption {
  id: string;
  label: string;
  src: string;
}

export const AVATAR_OPTIONS: AvatarOption[] = [
  { id: "avatar-01", label: "Mika", src: avatar01 },
  { id: "avatar-02", label: "Hikari", src: avatar02 },
  { id: "avatar-03", label: "Kiri", src: avatar03 },
  { id: "avatar-04", label: "Rota", src: avatar04 },
  { id: "avatar-05", label: "Natsu", src: avatar05 },
  { id: "avatar-06", label: "Sora", src: avatar06 },
  { id: "avatar-07", label: "Yume", src: avatar07 },
  { id: "avatar-08", label: "Hana", src: avatar08 },
];

export function resolveAvatarSrc(avatarId: string): string {
  const found = AVATAR_OPTIONS.find((item) => item.id === avatarId);
  return found ? found.src : avatar01;
}

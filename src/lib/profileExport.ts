import { ipc } from "@/lib/ipc";
import { storedNotifications } from "@/lib/notifications";
import { storedThemeId } from "@/lib/theme/apply";
import { storedClassicEdits } from "@/lib/theme/classicEdits";
import { DEFAULT_DENSITY, storedDensity } from "@/lib/theme/density";
import { FALLBACK_THEME_ID } from "@/lib/theme/load";
import { storedOverrides } from "@/lib/theme/overrides";
import { resolvePresentation, storedPresentationChoices } from "@/lib/theme/presentation";
import { storedSidebarCompact } from "@/lib/theme/sidebar";
import { resolveTypography, storedTypographyChoices } from "@/lib/theme/typography";
import type { NetworkConfig } from "@/types";

export const PROFILE_VERSION = 1;

function portableNetwork(config: NetworkConfig) {
  return {
    name: config.name,
    host: config.host,
    port: config.port,
    tls: config.tls,
    tlsVerify: config.tlsVerify,
    socks5Proxy: config.socks5Proxy,
    nick: config.nick,
    altNicks: config.altNicks,
    username: config.username,
    realname: config.realname,
    sasl:
      config.sasl === null
        ? null
        : { mechanism: config.sasl.mechanism, account: config.sasl.account },
    autojoin: config.autojoin,
    autoConnect: config.autoConnect,
    quitMessage: config.quitMessage,
    partMessage: config.partMessage,
    awayMessage: config.awayMessage,
  };
}

export async function buildPortableProfile() {
  const [networks, themes, highlightWords, mutedConversations] = await Promise.all([
    ipc.listNetworkConfigs(),
    ipc.listThemes(),
    ipc.highlightWords(),
    ipc.mutedConversations(),
  ]);

  return {
    format: "ircx-profile",
    version: PROFILE_VERSION,
    networks: networks.map(portableNetwork),
    appearance: {
      theme: storedThemeId() ?? FALLBACK_THEME_ID,
      installedThemes: themes.map((theme) => theme.id),
      density: storedDensity() ?? DEFAULT_DENSITY,
      /* Whole, as profile version 1 has always written it. */
      presentation: resolvePresentation(storedPresentationChoices()),
      /* Whole, as profile version 1 has always written it. */
      typography: resolveTypography(storedTypographyChoices()),
      sidebarCompact: storedSidebarCompact(),
      themeOverrides: storedOverrides(),
      /* Later than the rest of version 1, so an import may find none. */
      classicEdits: storedClassicEdits(),
    },
    notifications: {
      desktop: storedNotifications(),
      highlightWords,
      mutedConversations,
    },
    /* Empty since plugins, and uploads with them, left ircx. Still written,
       because version 1 has always carried both and an earlier ircx reading
       this profile requires them. */
    uploadProvider: null,
    plugins: [],
    omissions: [
      "Passwords, client-certificate paths, and connect commands are not included.",
      "Message history, drafts, and custom theme files are not included.",
    ],
  };
}

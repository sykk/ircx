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
import type { InstalledPlugin, NetworkConfig } from "@/types";

export const PROFILE_VERSION = 1;

/** The plugin ircx ships for uploads, whose settings a profile carries. */
export const UPLOADS_PLUGIN = "uploads";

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

/** The Uploads plugin's settings, in the shape profiles have always carried
 * them: where files go and how, never the token, the secret key or the form's
 * other fields, which can hold an API key. `null` when nothing was set. */
function portableUpload(uploads: InstalledPlugin | undefined) {
  if (uploads === undefined) return null;
  const setting = (key: string) => {
    const found = uploads.settings.find((field) => field.key === key);
    if (found === undefined || found.kind === "secret") return null;
    return found.value ?? found.default;
  };
  if (!uploads.settings.some((field) => field.isSet && field.kind !== "secret")) return null;
  const shape = setting("shape");
  const header = setting("header");
  return {
    endpoint: publicEndpoint(setting("endpoint") ?? ""),
    method: shape === "put" || shape === "s3" ? "PUT" : "POST",
    authHeader: shape === "s3" || header === null || header === "" ? null : header,
    s3Region: shape === "s3" ? setting("region") : null,
    formField: shape === "form" ? setting("file-field") : null,
  };
}

function publicEndpoint(endpoint: string): string {
  const withoutQuery = endpoint.split(/[?#]/, 1)[0] ?? endpoint;
  const scheme = withoutQuery.indexOf("://");
  if (scheme < 0) return withoutQuery;
  const authorityStart = scheme + 3;
  const pathStart = withoutQuery.indexOf("/", authorityStart);
  const authorityEnd = pathStart < 0 ? withoutQuery.length : pathStart;
  const authority = withoutQuery.slice(authorityStart, authorityEnd);
  const credentialEnd = authority.lastIndexOf("@");
  if (credentialEnd < 0) return withoutQuery;
  return `${withoutQuery.slice(0, authorityStart)}${authority.slice(credentialEnd + 1)}${withoutQuery.slice(authorityEnd)}`;
}

export async function buildPortableProfile() {
  const [networks, themes, plugins, highlightWords, mutedConversations] =
    await Promise.all([
      ipc.listNetworkConfigs(),
      ipc.listThemes(),
      ipc.listPlugins(),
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
      /* Whole, as profile version 1 has always written it. An import reads the
       * fields that differ from the default back as choices. */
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
    uploadProvider: portableUpload(plugins.find((plugin) => plugin.id === UPLOADS_PLUGIN)),
    plugins: plugins.map((plugin) => ({
      id: plugin.id,
      name: plugin.name,
      version: plugin.version,
      grants: plugin.grants,
    })),
    omissions: [
      "Passwords, upload credentials, upload form fields, client-certificate paths, and connect commands are not included.",
      "Message history, drafts, custom theme files, plugin code, and plugin local data are not included.",
    ],
  };
}

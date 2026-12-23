import { useCallback, useEffect, useState } from "react";
import {
  CheckField,
  Group,
  PrimaryButton,
  SecondaryButton,
  SelectField,
  TextField,
} from "@/components/onboarding/fields";
import { SettingsPage, useReportBusy } from "@/components/settings/SettingsPage";
import { useAnnounce } from "@/hooks/useAnnounce";
import { ipc, reasonOr } from "@/lib/ipc";
import type { AudioDevices, CallSettings, MediaDevice, VerifiedPerson } from "@/types";
import { MicrophoneTest } from "./MicrophoneTest";

/** The select's value for "whatever the system uses". */
const SYSTEM = "";

/** The choices for one device, with a saved one that is not plugged in kept
 * as a choice, so saving the page does not quietly forget it. */
function deviceOptions(devices: MediaDevice[], chosen: string | null, none = "The system's choice") {
  const options = [
    { value: SYSTEM, label: none },
    ...devices.map((device) => ({ value: device.id, label: device.name })),
  ];
  if (chosen !== null && !devices.some((device) => device.id === chosen)) {
    options.push({ value: chosen, label: `Not connected now: ${chosen}` });
  }
  return options;
}

/** Which microphone and speaker a call uses, and how it finds a way through
 * a router. */
export function CallsPage({ onDone }: { onDone: () => void }) {
  const [settings, setSettings] = useState<CallSettings | null>(null);
  const [stun, setStun] = useState("");
  const [turnUrl, setTurnUrl] = useState("");
  const [turnUsername, setTurnUsername] = useState("");
  // Never read back: empty keeps the one saved.
  const [turnPassword, setTurnPassword] = useState("");
  const [devices, setDevices] = useState<AudioDevices | null>(null);
  const [cameras, setCameras] = useState<MediaDevice[] | null>(null);
  const [busy, setBusyHere] = useState(false);
  const report = useReportBusy();
  const setBusy = useCallback(
    (running: boolean) => {
      setBusyHere(running);
      report(running);
    },
    [report],
  );
  const [error, setError] = useState<string | null>(null);
  const [said, setSaid] = useState<string | null>(null);
  useAnnounce(said ?? error);

  useEffect(() => {
    let live = true;
    void ipc.callSettings().then(
      (read) => {
        if (!live) return;
        setSettings(read);
        setStun(read.stun ?? "");
        setTurnUrl(read.turn?.url ?? "");
        setTurnUsername(read.turn?.username ?? "");
      },
      (reason: unknown) => {
        if (live) setError(reasonOr(reason, "The call settings could not be read."));
      },
    );
    // The list can take a moment while the system wakes its devices; the
    // page is usable before it arrives.
    void ipc.listAudioDevices().then(
      (listed) => {
        if (live) setDevices(listed);
      },
      () => {
        if (live) setDevices({ inputs: [], outputs: [] });
      },
    );
    void ipc.listCameras().then(
      (listed) => {
        if (live) setCameras(listed);
      },
      () => {
        if (live) setCameras([]);
      },
    );
    return () => {
      live = false;
    };
  }, []);

  async function save() {
    if (settings === null) return;
    setSaid(null);
    setError(null);
    setBusy(true);
    const url = turnUrl.trim();
    const saving: CallSettings = {
      ...settings,
      stun: stun.trim() === "" ? null : stun.trim(),
      turn:
        url === ""
          ? null
          : {
              url,
              username: turnUsername.trim(),
              password: turnPassword === "" ? null : turnPassword,
            },
      relayOnly: url !== "" && settings.relayOnly,
    };
    try {
      await ipc.setCallSettings(saving);
      setSettings(saving);
      setTurnPassword("");
      setSaid("Saved. The next call uses these.");
    } catch (reason) {
      setError(reasonOr(reason, "The call settings could not be saved."));
    } finally {
      setBusy(false);
    }
  }

  return (
    <SettingsPage
      title="Calls"
      blurb="Voice and video calls with one person, straight between the two of you. Nobody else carries the sound or the pictures, and no server is asked anything unless you name one here."
      onDone={() => {
        if (!busy) onDone();
      }}
    >
      {settings === null ? (
        <p
          role={error === null ? undefined : "alert"}
          className="text-[12px]"
          style={{ color: error === null ? "var(--text-muted)" : "var(--danger)" }}
        >
          {error ?? "Reading the settings…"}
        </p>
      ) : (
        <div className="flex max-w-[560px] flex-col gap-4">
          <Group title="Sound">
            {devices === null ? (
              <p className="text-[12px] text-[var(--text-muted)]">Looking for sound devices…</p>
            ) : (
              <>
                <SelectField
                  label="Microphone"
                  value={settings.input ?? SYSTEM}
                  options={deviceOptions(devices.inputs, settings.input)}
                  onChange={(input) =>
                    setSettings({ ...settings, input: input === SYSTEM ? null : input })
                  }
                />
                <MicrophoneTest input={settings.input} />
                <SelectField
                  label="Speaker or headphones"
                  value={settings.output ?? SYSTEM}
                  options={deviceOptions(devices.outputs, settings.output)}
                  onChange={(output) =>
                    setSettings({ ...settings, output: output === SYSTEM ? null : output })
                  }
                  hint="A device that is unplugged when a call starts leaves the call with the system's choice."
                />
              </>
            )}
            <CheckField
              label="Play sounds for calls"
              checked={settings.sounds}
              onChange={(sounds) => setSettings({ ...settings, sounds })}
              hint="A ring while somebody calls, a tone while you wait for an answer, and a short one when a call is held or ends. Quiet hours and muted people keep the ring quiet, and the call still shows."
            />
          </Group>

          <Group title="Camera">
            {cameras === null ? (
              <p className="text-[12px] text-[var(--text-muted)]">Looking for cameras…</p>
            ) : cameras.length === 0 && settings.camera === null ? (
              <p className="text-[12px] text-[var(--text-muted)]">
                No camera was found. Video calls still show the other person.
              </p>
            ) : (
              <SelectField
                label="Camera"
                value={settings.camera ?? SYSTEM}
                options={deviceOptions(cameras, settings.camera, "The first one found")}
                onChange={(camera) =>
                  setSettings({ ...settings, camera: camera === SYSTEM ? null : camera })
                }
                hint="Opened only while a video call has your camera on."
              />
            )}
          </Group>

          <Group title="Getting through a router">
            <p className="text-[11px] text-[var(--text-muted)]">
              A call connects on its own over a home network, over IPv6, or where one of you can
              be reached. Two people who are both behind routers usually need a STUN server to
              find each other.
            </p>
            <TextField
              label="STUN server"
              value={stun}
              onChange={setStun}
              placeholder="stun:stun.example.org:3478"
              optional
              hint="Asked for this machine's public address at the start of every call, which tells whoever runs it that you are making one. Left empty, nothing is asked."
            />
          </Group>

          <Group title="Relaying">
            <p className="text-[11px] text-[var(--text-muted)]">
              Where nothing else gets through, a TURN server carries the call's sound between you.
              Whoever runs it can see when you call and how much, though not what is said.
            </p>
            <TextField
              label="TURN server"
              value={turnUrl}
              onChange={setTurnUrl}
              placeholder="turn:turn.example.org:3478"
              optional
            />
            <TextField
              label="Username"
              value={turnUsername}
              onChange={setTurnUsername}
              optional
            />
            <TextField
              label="Password"
              type="password"
              value={turnPassword}
              onChange={setTurnPassword}
              optional
              hint={
                settings.turn === null
                  ? "Kept in the system keyring, not with the other settings."
                  : "Left empty, the password already saved is kept. It is in the system keyring, not with the other settings."
              }
            />
            <CheckField
              label="Relay every call"
              checked={turnUrl.trim() !== "" && settings.relayOnly}
              disabled={turnUrl.trim() === ""}
              onChange={(relayOnly) => setSettings({ ...settings, relayOnly })}
              hint="The other side sees only the relay's address, never this machine's. A call fails rather than go without the relay."
            />
          </Group>

          <div className="flex items-center gap-3">
            <PrimaryButton type="button" onClick={() => void save()} disabled={busy}>
              Save
            </PrimaryButton>
            {said !== null && <span className="text-[12px] text-[var(--text-muted)]">{said}</span>}
            {error !== null && (
              <span role="alert" className="text-[12px] text-[var(--danger)]">
                {error}
              </span>
            )}
          </div>

          <VerifiedPeople />
        </div>
      )}
    </SettingsPage>
  );
}

/** Everybody whose code the reader compared, each of whom can be forgotten.
 * It acts at once, apart from the page's Save. */
function VerifiedPeople() {
  const [people, setPeople] = useState<VerifiedPerson[]>([]);
  const [error, setError] = useState<string | null>(null);
  useAnnounce(error);

  const read = useCallback(() => {
    void ipc.verifiedPeople().then(setPeople, (reason: unknown) =>
      setError(reasonOr(reason, "Who you have verified could not be read.")),
    );
  }, []);
  useEffect(read, [read]);

  const forget = async (person: VerifiedPerson) => {
    try {
      await ipc.forgetVerified(person.network, person.nick);
      setError(null);
      read();
    } catch (reason) {
      setError(reasonOr(reason, "That could not be forgotten."));
    }
  };

  return (
    <Group title="Verified people">
      {people.length === 0 ? (
        <p className="text-[11px] text-[var(--text-muted)]">
          Nobody yet. During a call, compare the code with the other person and choose It matches.
        </p>
      ) : (
        <ul className="flex flex-col gap-1">
          {people.map((person) => (
            <li
              key={`${person.network}\u0000${person.nick}`}
              className="flex items-center justify-between gap-2 rounded-[var(--radius-sm)] px-2 py-1.5 hover:bg-[var(--surface-hover)]"
            >
              <span className="min-w-0 truncate text-[13px] text-[var(--text-primary)]">
                <span className="font-[family-name:var(--font-mono)]">{person.nick}</span>
                <span className="text-[var(--text-muted)]"> on {person.networkName}</span>
              </span>
              <SecondaryButton
                label={`Forget ${person.nick} on ${person.networkName}`}
                onClick={() => void forget(person)}
              >
                Forget
              </SecondaryButton>
            </li>
          ))}
        </ul>
      )}
      <p className="text-[11px] text-[var(--text-muted)]">
        A call with someone verified shows a shield. If their key ever changes, the call is refused
        before anything is sent, until you compare the new code.
      </p>
      {error !== null && (
        <p role="alert" className="text-[12px] text-[var(--danger)]">
          {error}
        </p>
      )}
    </Group>
  );
}

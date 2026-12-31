import { type ReactNode, useCallback, useEffect, useState } from "react";
import changelog from "../CHANGELOG.md?raw";
import { type Update, checkUpdate, installUpdate, loadUpdate, openGithub } from "./api";

const LOOK_EVERY = 500;

interface Release {
  version: string;
  date: string;
  points: string[];
}

function releasesIn(text: string): Release[] {
  return text
    .split(/^## /m)
    .slice(1)
    .map((part) => {
      const [title, ...lines] = part.split(/\r?\n/);
      const [, version, date] = /^(\S+)(?: \((.+)\))?/.exec(title) ?? [];
      const points = lines.filter((line) => line.startsWith("- ")).map((line) => line.slice(2));
      return { version: version ?? title, date: date ?? "", points };
    });
}

const KNOWN = releasesIn(changelog);

function describe(update: Update): string | null {
  switch (update.state) {
    case "checking":
      return "Checking";
    case "current":
      return "Up to date";
    case "downloading":
      return `Downloading ${update.version}, ${update.percent}%`;
    case "ready":
      return `${update.version} is ready`;
    default:
      return null;
  }
}

interface Props {
  automatic: ReactNode;
  installsItself: boolean;
  playing: boolean;
  onError: (error: unknown) => void;
}

export function ReleasesTab({ automatic, installsItself, playing, onError }: Props) {
  const [update, setUpdate] = useState<Update | null>(null);
  const [leaving, setLeaving] = useState(false);

  const look = useCallback(() => loadUpdate().then(setUpdate, onError), [onError]);
  useEffect(() => {
    void look();
    const timer = setInterval(() => void look(), LOOK_EVERY);
    return () => clearInterval(timer);
  }, [look]);

  if (!update) return null;
  const { state } = update;
  const fresh = releasesIn(update.notes ?? "").filter((it) =>
    KNOWN.every((known) => known.version !== it.version),
  );
  const hint = !update.installed
    ? "This copy wasn't installed with the setup, so it can't update itself."
    : state !== "ready"
      ? update.problem
      : playing
        ? "Roblox is open. After a restart, multi accounts may need it closed first."
        : `A restart takes a few seconds.${
            installsItself ? " Or just close the app, that installs it too." : ""
          }`;

  return (
    <div className="whole">
      <div className="row wide">
        <span className="between">
          Version {update.current}
          <i>{describe(update)}</i>
        </span>
        <span className="tools">
          <button type="button" onClick={() => void openGithub().catch(onError)}>
            GitHub
          </button>
          {state === "ready" ? (
            <button
              type="button"
              className="main"
              disabled={leaving}
              onClick={() => {
                setLeaving(true);
                installUpdate().catch((error) => {
                  setLeaving(false);
                  onError(error);
                });
              }}
            >
              {leaving ? "Updating" : "Restart"}
            </button>
          ) : (
            <button
              type="button"
              disabled={!update.installed || state === "checking" || state === "downloading"}
              onClick={() => void checkUpdate().then(look, onError)}
            >
              Check
            </button>
          )}
        </span>
      </div>
      {automatic}
      {hint && <p className={update.problem ? "failed" : "hint"}>{hint}</p>}
      <div className="releases" tabIndex={0}>
        {[...fresh, ...KNOWN].map((release) => (
          <section key={release.version}>
            <h4>
              <b>{release.version}</b>
              {fresh.includes(release) ? "new" : release.date}
            </h4>
            <ul>
              {release.points.map((point) => (
                <li key={point}>{point}</li>
              ))}
            </ul>
          </section>
        ))}
      </div>
    </div>
  );
}

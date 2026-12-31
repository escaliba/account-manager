import { useCallback, useEffect, useRef, useState } from "react";
import type { Account } from "./api";
import { useSure } from "./useSure";

const SAVE_DELAY = 500;

interface Notes {
  alias: string;
  description: string;
}

interface Props {
  accounts: Account[];
  groups: string[];
  doing: string | null;
  nameOf: (account: Account) => string;
  onEdit: (userId: number, alias: string, description: string) => void;
  onGroup: (group: string) => void;
  onBrowser: () => void;
  onRemove: () => void;
}

export function Details(props: Props) {
  const { accounts, groups, doing, nameOf, onEdit, onGroup, onBrowser, onRemove } = props;
  const { sure, ask, forget, confirm } = useSure();
  const none = accounts.length === 0;
  const only = accounts.length === 1 ? accounts[0] : null;
  const shared = accounts.every((account) => account.group === accounts[0].group);

  return (
    <section className="details">
      <h2>
        <span>
          {none ? "No account picked" : only ? nameOf(only) : `${accounts.length} accounts`}
        </span>
        {only && doing && <span className="doing">{doing}</span>}
      </h2>
      <NotesFields key={only?.user_id ?? 0} account={only} onEdit={onEdit}>
        <GroupField
          key={`${accounts.length}-${only?.user_id}-${accounts[0]?.group}`}
          value={!none && shared ? accounts[0].group : ""}
          groups={groups}
          disabled={none}
          onGroup={onGroup}
        />
      </NotesFields>
      <div className="keys">
        {sure ? (
          <>
            <button type="button" onClick={forget}>
              Keep
            </button>
            <button
              type="button"
              className="final"
              onClick={() =>
                confirm(() => {
                  forget();
                  onRemove();
                })
              }
            >
              {accounts.length > 1 ? `Remove ${accounts.length}` : "Remove"}
            </button>
          </>
        ) : (
          <>
            <button type="button" disabled={none} onClick={onBrowser}>
              Browser
            </button>
            <button type="button" disabled={none} onClick={ask}>
              Remove
            </button>
          </>
        )}
      </div>
    </section>
  );
}

interface NotesProps {
  account: Account | null;
  onEdit: Props["onEdit"];
  children: React.ReactNode;
}

function NotesFields({ account, onEdit, children }: NotesProps) {
  const [draft, setDraft] = useState<Notes | null>(null);
  const unsaved = useRef<Notes | null>(null);
  const notes = draft ?? { alias: account?.alias ?? "", description: account?.description ?? "" };
  const userId = account?.user_id;

  const save = useCallback(() => {
    const next = unsaved.current;
    if (!next || userId === undefined) return;
    unsaved.current = null;
    setDraft(null);
    onEdit(userId, next.alias, next.description);
  }, [userId, onEdit]);

  useEffect(() => {
    if (!draft) return;
    const timer = setTimeout(save, SAVE_DELAY);
    return () => clearTimeout(timer);
  }, [draft, save]);

  useEffect(() => save, [save]);

  const type = (change: Partial<Notes>) => {
    const next = { ...notes, ...change };
    unsaved.current = next;
    setDraft(next);
  };

  return (
    <>
      <div className="pair">
        <input
          value={notes.alias}
          placeholder="Alias"
          aria-label="Alias"
          spellCheck={false}
          disabled={!account}
          onChange={(event) => type({ alias: event.target.value })}
          onBlur={save}
        />
        {children}
      </div>
      <textarea
        value={notes.description}
        placeholder="Description"
        aria-label="Description"
        spellCheck={false}
        disabled={!account}
        onChange={(event) => type({ description: event.target.value })}
        onBlur={save}
      />
    </>
  );
}

interface GroupProps {
  value: string;
  groups: string[];
  disabled: boolean;
  onGroup: (group: string) => void;
}

function GroupField({ value, groups, disabled, onGroup }: GroupProps) {
  const [text, setText] = useState(value);
  const save = () => {
    const next = text.trim();
    if (next && next !== value) onGroup(next);
    else setText(value);
  };
  return (
    <>
      <input
        value={text}
        placeholder="Group"
        aria-label="Group"
        list="groups"
        spellCheck={false}
        disabled={disabled}
        onFocus={(event) => event.target.select()}
        onChange={(event) => setText(event.target.value)}
        onBlur={save}
        onKeyDown={(event) => event.key === "Enter" && event.currentTarget.blur()}
      />
      <datalist id="groups">
        {groups.map((group) => (
          <option key={group} value={group} />
        ))}
      </datalist>
    </>
  );
}

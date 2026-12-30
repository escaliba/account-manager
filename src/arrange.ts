import type { Account } from "./api";

export const SORTS = { custom: "Custom", name: "Name", note: "Description", recent: "Last used" };
export type Sort = keyof typeof SORTS;

export interface Group {
  name: string;
  accounts: Account[];
}

const compare = new Intl.Collator(undefined, { sensitivity: "base", numeric: true }).compare;

const ORDER: Record<Sort, (a: Account, b: Account) => number> = {
  custom: () => 0,
  name: (a, b) => compare(a.username, b.username),
  note: (a, b) =>
    Number(!a.description) - Number(!b.description) || compare(a.description, b.description),
  recent: (a, b) => b.last_used - a.last_used,
};

export function arrange(accounts: Account[], query: string, sort: Sort): Group[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const groups = new Map<string, Account[]>();
  for (const account of accounts) {
    const text = [
      account.username,
      account.display_name,
      account.alias,
      account.description,
      account.group,
    ]
      .join("\n")
      .toLowerCase();
    if (!words.every((word) => text.includes(word))) continue;
    const group = groups.get(account.group);
    if (group) group.push(account);
    else groups.set(account.group, [account]);
  }
  return [...groups]
    .map(([name, members]) => ({ name, accounts: members.sort(ORDER[sort]) }))
    .sort((a, b) => compare(a.name, b.name));
}

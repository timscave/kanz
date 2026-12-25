import type { Connection, Moment, Status } from "../api/generated";
import type { AdminWrite } from "../store/Store";
import type { Input, Reply } from "../store/server";

const at = (text: string): Moment => ({ at: 0, text });
const NOW = at("today at 09:30");
const FINE = "everything adds up";

const connection = (id: number, name: string, kind: string, used: string): Connection => ({
  id,
  name,
  kind,
  created: at("28 Nov at 10:00"),
  last_used: at(used),
  revoked: null,
});

/** What the page asks about the file and the connected apps. */
export type OfTheFile = AdminWrite | "get_status" | "get_admin_log";

/** What the sample's server would say of itself: the connected apps, the checks and the backups. */
export class Owner {
  #status: Status = {
    version: "0.1.0",
    file: "/home/sample/.local/share/kanz/budget.db",
    bytes: 1_400_000,
    file_version: 1,
    changes: 698,
    last_change: null,
    connections: [
      connection(1, "Assistant on this computer", "mcp", "today at 09:12"),
      connection(2, "Assistant on the phone", "mcp", "yesterday at 19:30"),
      {
        ...connection(3, "Spreadsheet script", "token", "1 Dec at 18:00"),
        revoked: at("2 Dec at 08:00"),
      },
    ],
    limits: {
      amount: { milli: 5_000_000, text: "5\u202f000.00" },
      lines: 50,
      changes_an_hour: 120,
    },
    assistant_limits: { amount: null, lines: null, changes_an_hour: null },
    checked: {
      when: at("today at 09:00"),
      fine: true,
      text: `Checked today at 09:00, ${FINE}`,
      problems: [],
    },
    backups: { folder: "/home/sample/.local/share/kanz/backups", kept: 30, files: [] },
  };

  answer(name: OfTheFile, input: Input): Reply {
    const { connections } = this.#status;
    const id = 1 + Math.max(...connections.map((one) => one.id));
    const add = (called: string, kind: string) => {
      const made: Connection = { id, name: called, kind, created: NOW, last_used: null };
      this.#status = { ...this.#status, connections: [made, ...connections] };
    };
    switch (name) {
      case "get_status":
        return { result: this.#status };
      case "get_admin_log":
        return { result: { entries: [] } };
      case "add_connection": {
        const called = String(input.name).trim();
        add(called, "token");
        return { result: { id, name: called, token: "a-token-of-the-sample" } };
      }
      case "connect_assistant":
        add("Assistant on this computer", "mcp");
        return { result: { did: "Connected Assistant on this computer" } };
      case "revoke_connection": {
        const revoke = (one: Connection) =>
          one.id === input.connection ? { ...one, revoked: NOW } : one;
        this.#status = { ...this.#status, connections: connections.map(revoke) };
        return { result: { did: "Revoked" } };
      }
      case "check_books": {
        const checked = {
          when: NOW,
          fine: true,
          text: `Checked ${NOW.text}, ${FINE}`,
          problems: [],
        };
        this.#status = { ...this.#status, checked };
        return { result: checked };
      }
      case "make_backup":
        return { result: this.#status.backups };
      case "export_budget":
      case "open_backups":
        return {
          problem: { code: "refused", message: "The sample has no folder.", next: null },
        };
    }
  }
}

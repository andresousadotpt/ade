/// <reference types="node" />
import { mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { daemonArgs, type DaemonOptions } from "../../../apps/desktop/src/daemon.ts";
import { readSetup, SetupFile } from "../../../apps/desktop/src/role.ts";

// What the shell of the desktop keeps about this computer.

let folder: string;
const file = () => join(folder, "computer.json");
const open = () => new SetupFile(file(), folder);
beforeEach(() => void (folder = mkdtempSync(join(tmpdir(), "ade-role-"))));
afterEach(() => rmSync(folder, { recursive: true, force: true }));

describe("what this computer does", () => {
  it("is not chosen on a new computer, and stays so after the helper made its database", () => {
    expect(open().now()).toEqual({ role: null, step: "role" });
    writeFileSync(join(folder, "ade.sqlite3"), "");
    expect(open().now()).toEqual({ role: null, step: "role" });
  });

  it("is a server where ADE was used before", () => {
    writeFileSync(join(folder, "ade.sqlite3"), "");
    expect(open().now()).toEqual({ role: "server", step: "done" });
  });

  it("is asked again when the choice of a client is lost, and not when the one of a server is", () => {
    const setup = open();
    setup.setRole("client");
    writeFileSync(join(folder, "ade.sqlite3"), "");
    rmSync(file());
    expect(open().now()).toEqual({ role: null, step: "role" });
    open().setRole("server");
    rmSync(file());
    expect(open().now()).toEqual({ role: "server", step: "done" });
  });

  it("opens also when nothing can be written, and a choice then says so", () => {
    writeFileSync(join(folder, "no-folder"), "");
    const setup = new SetupFile(join(folder, "no-folder/computer.json"), join(folder, "no-folder/server"));
    expect(setup.now()).toEqual({ role: null, step: "role" });
    expect(() => setup.setRole("client")).toThrow();
    expect(setup.now().role).toBeNull();
  });

  it("is asked again when the file makes no sense, also when there is a database", () => {
    writeFileSync(join(folder, "ade.sqlite3"), "");
    writeFileSync(file(), "{");
    expect(open().now()).toEqual({ role: null, step: "role" });
  });

  it("is on the disk after each step, and only for this user", () => {
    const setup = open();
    expect(() => setup.setStep("done")).toThrow();
    setup.setRole("client");
    setup.setStep("start");
    expect(JSON.parse(readFileSync(file(), "utf8"))).toEqual({ role: "client", step: "start" });
    expect(statSync(file()).mode & 0o777).toBe(0o600);
    setup.setStep("done");
    setup.setRole("server");
    expect(open().now()).toEqual({ role: "server", step: "done" });
  });

  it("has only values that ADE knows", () => {
    for (const wrong of ["", "[]", "null", '{"role":"other","step":"done"}', '{"role":"server","step":"end"}', '{"role":null,"step":"done"}', '{"role":"server"}']) expect(readSetup(wrong), wrong).toBeUndefined();
  });
});

it("starts the helper of a client without agents and without other ports", () => {
  const all: DaemonOptions = { client: false, program: "/ade", data: "/data", agents: "/agents.json", worktrees: "/copies", phones: { port: "7422", origin: "https://mac-mini.example.ts.net", files: "/files" }, servers: "/servers", machinePort: "41830", bench: false };
  expect(daemonArgs({ ...all, client: true })).toEqual(["--port", "0", "--data", "/data", "--worktrees", "/copies", "--servers", "/servers", "--client"]);
  expect(daemonArgs(all)).not.toContain("--client");
  expect(daemonArgs(all)).toContain("--machine-port");
});

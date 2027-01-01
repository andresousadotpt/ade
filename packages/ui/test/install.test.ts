import { describe, expect, it } from "vitest";
import { addressFor, hostName, isOlder, portOf } from "../src/install-words.ts";

describe("a server on another computer", () => {
  it("gets its name and its address from what the user types for ssh", () => {
    expect(["hetzner-1", "ade@hetzner-1", " ssh -p 2222 ade@hetzner-1.example.ts.net ", "ssh -p2222 hetzner-1", "hetzner-1 -J jump@gate -i ~/key"].map(hostName)).toEqual(Array(5).fill("hetzner-1"));
    expect(hostName("ade@203.0.113.24")).toBe("203.0.113.24");
    expect(addressFor("ade@203.0.113.24", null)).toBe("http://203.0.113.24:41830");
    expect(addressFor("box", "hetzner-1.example.ts.net")).toBe("http://hetzner-1.example.ts.net:41830");
    expect([portOf("http://hetzner-1:5000"), portOf(null)]).toEqual([5000, 41830]);
  });

  it("is older only when its version is certainly lower", () => {
    expect([["0.9.1", "0.10.0"], ["0.1", "0.1.1"], ["1.0.0", "2.0.0"]].map(([a, b]) => isOlder(a!, b!))).toEqual([true, true, true]);
    expect([["0.1.0", "0.1.0"], ["0.1", "0.1.0"], ["2.0.0", "1.9.9"], ["", "1.0"], ["new", "1.0"], ["1.0", ""]].map(([a, b]) => isOlder(a!, b!))).toEqual(Array(6).fill(false));
  });
});

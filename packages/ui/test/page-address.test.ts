import { afterEach, expect, it } from "vitest";
import { placesIn } from "../src/beside.ts";
import { pageLinks, pageOf, readPageAddress, shortAddress } from "../src/page-address.ts";

afterEach(() => { delete pageLinks.open; });

it("a short address should be enough", () => {
  const here: Record<string, string> = {
    "3000": "http://localhost:3000/",
    ":3000": "http://localhost:3000/",
    "3000/orders?month=7": "http://localhost:3000/orders?month=7",
    " localhost:3000/orders ": "http://localhost:3000/orders",
    "LOCALHOST:3000": "http://localhost:3000/",
    "app.localhost:3000": "http://app.localhost:3000/",
    "127.0.0.1:3000": "http://127.0.0.1:3000/",
    "127.1:3000": "http://127.0.0.1:3000/",
    "[::1]:3000": "http://[::1]:3000/",
    "https://localhost:3000": "https://localhost:3000/",
    "http://0.0.0.0:3000/x": "http://localhost:3000/x",
    "http://[::]:3000": "http://localhost:3000/",
  };
  for (const [typed, address] of Object.entries(here)) expect(readPageAddress(typed), typed).toEqual({ here: address });
});

it("an address of the web should stay outside", () => {
  for (const [typed, address] of Object.entries({
    "example.com": "https://example.com/",
    "http://example.com/x": "http://example.com/x",
    "localhost.example.com:3000": "https://localhost.example.com:3000/",
    "http://127.0.0.1.example.com": "http://127.0.0.1.example.com/",
    "192.168.1.5:3000": "https://192.168.1.5:3000/",
  })) expect(readPageAddress(typed), typed).toEqual({ outside: address });
  for (const typed of ["", "orders", "the orders page", "file:///etc/hosts", "app://ade/", "javascript:alert(1)", "data:text/html,x", "http://user:pass@localhost:3000", "http://", "localhost:99999", `localhost:3000/${"x".repeat(9_000)}`]) expect(readPageAddress(typed), typed).toBeUndefined();
});

it("the field should leave out what is always there", () => {
  expect(shortAddress("http://localhost:3000/")).toBe("localhost:3000");
  expect(shortAddress("http://localhost:3000/orders")).toBe("localhost:3000/orders");
  expect(shortAddress("http://localhost:3000/?a=1")).toBe("localhost:3000/?a=1");
  expect(shortAddress("https://localhost:3000/")).toBe("https://localhost:3000");
});

it("only a link to a program should open beside the chat, and only where there is a browser", () => {
  expect(pageOf("http://localhost:3000")).toBeUndefined();
  pageLinks.open = () => {};
  expect(pageOf("http://localhost:3000")).toBe("http://localhost:3000/");
  for (const href of ["https://example.com/", "3000", "localhost:3000", "orders.ts", "file:///etc/hosts"]) expect(pageOf(href), href).toBeUndefined();
});

it("programs should be there once, and those of the session first", () => {
  const port = (port: number, session: string | null = null, own = false) => ({ port, open: false, program: "node", session, own });
  const { own, others } = placesIn([port(1, null, true), port(3000), port(3000, "a"), port(4000, "b"), port(4000), port(5000, "a"), port(5000, "a")], "a");
  expect(own.map(({ port }) => port)).toEqual([3000, 5000]);
  expect(others.map(({ port, session }) => [port, session])).toEqual([[4000, "b"]]);
});

import type { Phone, PhoneCode, Phones as Answer } from "@ade/client";
import { useCallback, useEffect, useRef, useState } from "react";
import { client, useConnected } from "./core.ts";
import { Icon } from "./icons.tsx";
import { showHidden } from "./hidden-characters.ts";
import { serveCommand } from "./links.ts";
import { qrCode } from "./qr.ts";

const LOOK_EVERY = 2_000;
/** An example, for when the server has no port for phones. */
const PORT = 7422;
const EXAMPLE = "https://<computer>.<tailnet>.ts.net";

const words = (error: unknown) => (error instanceof TypeError ? "The server did not answer" : (error as Error).message);

/** Adds and removes phones, as a page of Settings. The code is in this component only, and nothing in here is saved or logged. */
export default function Phones() {
  const connected = useConnected();
  const [answer, setAnswer] = useState<Answer>();
  const [code, setCode] = useState<PhoneCode & { known: Set<string> }>();
  const [problem, setProblem] = useState("");
  const [asking, setAsking] = useState(false);

  const look = useCallback(() => client.home.phones().then((next) => {
    setAnswer(next);
    // The code works once, so it is gone when a new phone is here.
    setCode((old) => (old && next.phones.some(({ id }) => !old.known.has(id)) ? undefined : old));
  }, (error: unknown) => setProblem(words(error))), []);
  useEffect(() => {
    if (!connected) return;
    setProblem("");
    void look();
    const timer = setInterval(() => void look(), LOOK_EVERY);
    return () => clearInterval(timer);
  }, [connected, look]);

  const make = () => {
    setAsking(true);
    setProblem("");
    client.home.newPhoneCode().then(
      (made) => setCode({ ...made, known: new Set(answer!.phones.map(({ id }) => id)) }),
      (error: unknown) => setProblem(words(error)),
    ).finally(() => setAsking(false));
  };
  const remove = (phone: Phone) => {
    setProblem("");
    client.home.removePhone(phone.id).then(look, (error: unknown) => setProblem(words(error)));
  };

  return (
    <div className="phones" data-testid="phones">
      {!answer ? !problem && <p className="status running">{connected ? "Asking the server" : "Reconnecting"}</p>
        : answer.address === null || answer.port === null ? <Off />
        : (
          <>
            <ul className="facts">
              <li><Icon name="phone" /><span>Open Tailscale on the phone and sign in.</span></li>
              <li><Icon name="camera" /><span>Scan the code with the camera, and add the page to your Home Screen.</span></li>
            </ul>
            <Address address={answer.address} />
            <Code code={code} busy={asking || !connected} make={make} />
            <p className="form-note" data-testid="phones-reach">A phone can use this computer and the other servers that this computer can control. It can't change variables.</p>
            {serveCommand(answer.address, answer.port) && (
              <details open={answer.phones.length === 0 || undefined}>
                <summary>If the phone can't open the address, turn on Tailscale Serve</summary>
                <Serve command={serveCommand(answer.address, answer.port)!} />
              </details>
            )}
            <List phones={answer.phones} remove={remove} />
          </>
        )}
      {problem && <p className="dialog-error" role="alert" data-testid="phones-error">{problem}</p>}
    </div>
  );
}

function Off() {
  return (
    <div className="phones-off" data-testid="phones-off">
      <p>Phones can't connect yet. Two steps turn it on.</p>
      <p><strong>1.</strong> Make this computer reachable for your own Tailscale network</p>
      <Serve command={serveCommand(EXAMPLE, PORT)!} />
      <p><strong>2.</strong> Start ADE again with these two variables, and your computer's own address</p>
      <Copied text={`ADE_PHONE_PORT=${PORT} ADE_PHONE_ORIGIN=${EXAMPLE}`} />
    </div>
  );
}

/** ADE only shows the command. The user decides, because the name of the computer becomes public. */
function Serve({ command }: { command: string }) {
  return (
    <>
      <p className="form-note warning" data-testid="serve-warning">
        Read this first: the certificate for HTTPS puts the full Tailscale name of this computer in a public list. Anyone can read that list, and the name can't be taken out again.
      </p>
      <p className="form-note">Only devices in your Tailscale network can open the address. Run this yourself in a terminal:</p>
      <Copied text={command} />
    </>
  );
}

function Copied({ text }: { text: string }) {
  const line = useRef<HTMLElement>(null);
  const [copied, setCopied] = useState(false);
  const copy = () => {
    // The page has no right to use the clipboard by itself. This works, because it is a click of the user.
    getSelection()!.selectAllChildren(line.current!);
    setCopied(document.execCommand("copy"));
  };
  return (
    <div className="copied">
      <code ref={line} data-testid="command">{text}</code>
      <button type="button" className="secondary" data-testid="copy" onClick={copy}>{copied ? "Copied" : "Copy"}</button>
    </div>
  );
}

/** The picture has the address only. Someone who sees it can't connect with it. */
function Address({ address }: { address: string }) {
  const rows = qrCode(address);
  const size = (rows?.length ?? 0) + 8;
  const path = rows?.flatMap((row, y) => row.map((dark, x) => (dark ? `M${x + 4} ${y + 4}h1v1h-1z` : ""))).join("");
  return (
    <div className="phone-address">
      {rows && (
        <svg viewBox={`0 0 ${size} ${size}`} role="img" aria-label={`QR code for ${address}`} data-testid="qr" shapeRendering="crispEdges">
          <rect width={size} height={size} fill="#ffffff" />
          <path d={path} fill="#000000" />
        </svg>
      )}
      <div>
        <p>Or open this address on the phone</p>
        <p className="address" data-testid="phone-address">{address}</p>
      </div>
    </div>
  );
}

function Code({ code, busy, make }: { code: PhoneCode | undefined; busy: boolean; make: () => void }) {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    if (!code) return;
    setNow(Date.now());
    const timer = setInterval(() => setNow(Date.now()), 500);
    return () => clearInterval(timer);
  }, [code]);
  const left = code ? Math.ceil((code.expiresAt - now) / 1_000) : 0;
  const valid = code !== undefined && left > 0;
  return (
    <div className="phone-code">
      {valid && <output className="code" data-testid="phone-code" aria-label={[...code.code].join(" ")}>{/* Two halves are easier to read. The space is no part of it. */}<span>{code.code.slice(0, 3)}</span><span>{code.code.slice(3)}</span></output>}
      <span className="form-note" data-testid="phone-code-time">
        {!code ? "Then type a code on the phone. It works once, for 5 minutes" : valid ? `Then type this on the phone. It works once, for ${Math.floor(left / 60)}:${String(left % 60).padStart(2, "0")}` : "This code is too old"}
      </span>
      <button type="button" className={code ? "secondary" : "primary"} data-testid="phone-code-new" disabled={busy} onClick={make}>{code ? "New code" : "Show a code"}</button>
    </div>
  );
}

const when = (time: number) => new Date(time).toLocaleString(undefined, { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });

function List({ phones, remove }: { phones: Phone[]; remove: (phone: Phone) => void }) {
  const [sure, setSure] = useState<string>();
  if (phones.length === 0) return <p className="form-note" data-testid="phones-none">No phone is connected to this server yet</p>;
  return (
    <ul className="phone-list">
      {phones.map((phone) => (
        <li key={phone.id} data-testid="phone">
          <span className="code-order">{showHidden(phone.name).text}</span>
          <span className={phone.connected ? "status allowed" : "status info"}>{phone.connected ? "Connected" : `Last seen ${when(phone.lastSeenAt)}`}</span>
          {sure === phone.id ? (
            <>
              <button type="button" className="secondary error" data-testid="phone-remove-sure" autoFocus onClick={() => { setSure(undefined); remove(phone); }}>Remove now</button>
              <button type="button" className="quiet-button" onClick={() => setSure(undefined)}>Keep</button>
            </>
          ) : <button type="button" className="secondary" data-testid="phone-remove" onClick={() => setSure(phone.id)}>Remove</button>}
        </li>
      ))}
    </ul>
  );
}

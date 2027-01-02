import { marked, type Token, type Tokens } from "marked";
import { memo, useRef, type ReactNode } from "react";
import { BlockStream, chunks, codeText, type Block } from "./blocks.ts";
import { pageLinks, pageOf } from "./page-address.ts";

/** An unfinished block longer than this is shown as plain text until it ends. */
const LONGEST_LIVE_BLOCK = 16_000;

/**
 * Draws a message. Only its last block is read again when text is added.
 *
 * Messages come from agents, so nothing in them becomes HTML: the parser only makes tokens, and
 * React turns them into elements. HTML in a message is shown as text.
 */
export function Markdown({ text }: { text: string }) {
  const stream = useRef<BlockStream>(null);
  stream.current ??= new BlockStream();
  return stream.current.update(text).map((block, i) => (
    <BlockView key={i} source={block.source} code={block.code} open={block.open} />
  ));
}

const BlockView = memo(function BlockView(block: Block) {
  if (block.code) return <Code text={codeText(block)} />;
  if (block.open && block.source.length > LONGEST_LIVE_BLOCK) return <p>{block.source}</p>;
  return <>{blocks(marked.lexer(block.source))}</>;
});

function Code({ text }: { text: string }) {
  return <pre>{chunks(text).map((part, i) => <Chunk key={i} text={part} />)}</pre>;
}
const Chunk = memo(({ text }: { text: string }) => <code>{text}</code>);

const blocks = (tokens: Token[]): ReactNode[] => tokens.map(block);

function block(token: Token, key: number): ReactNode {
  const t = token as Tokens.Generic;
  switch (t.type) {
    case "space":
    case "def":
      return null;
    case "heading":
      // Messages must not add page headings, so the level only changes the look.
      return <p key={key} className={t.depth < 3 ? "h1" : "h2"}>{inline(t.tokens)}</p>;
    case "paragraph":
      return <p key={key}>{inline(t.tokens)}</p>;
    case "text":
      return <span key={key}>{t.tokens ? inline(t.tokens) : t.text}</span>;
    case "code":
      return <Code key={key} text={t.text} />;
    case "blockquote":
      return <blockquote key={key}>{blocks(t.tokens ?? [])}</blockquote>;
    case "hr":
      return <hr key={key} />;
    case "list": {
      const items = (t as Tokens.List).items.map((item, i) => (
        <li key={i}>
          {item.task && <input type="checkbox" checked={item.checked === true} disabled />}
          {blocks(item.tokens.filter((x) => x.type !== "checkbox"))}
        </li>
      ));
      return t.ordered ? <ol key={key} start={Number(t.start)}>{items}</ol> : <ul key={key}>{items}</ul>;
    }
    case "table": {
      const table = t as Tokens.Table;
      return (
        <table key={key}>
          <thead><tr>{table.header.map((cell, i) => <th key={i}>{inline(cell.tokens)}</th>)}</tr></thead>
          <tbody>
            {table.rows.map((row, i) => <tr key={i}>{row.map((cell, j) => <td key={j}>{inline(cell.tokens)}</td>)}</tr>)}
          </tbody>
        </table>
      );
    }
    default:
      return <p key={key}>{t.raw}</p>;
  }
}

function inline(tokens: Token[] | undefined): ReactNode[] {
  return (tokens ?? []).map((token, key) => {
    const t = token as Tokens.Generic;
    switch (t.type) {
      case "text":
        return t.tokens ? <span key={key}>{inline(t.tokens)}</span> : t.text;
      case "escape":
        return t.text;
      case "strong":
        return <strong key={key}>{inline(t.tokens)}</strong>;
      case "em":
        return <em key={key}>{inline(t.tokens)}</em>;
      case "del":
        return <del key={key}>{inline(t.tokens)}</del>;
      case "codespan":
        return <code key={key}>{t.text}</code>;
      case "br":
        return <br key={key} />;
      case "link": {
        const page = pageOf(t.href);
        if (page !== undefined) return <button key={key} type="button" className="link" data-testid="page-link" title={page} onClick={() => pageLinks.open!(page)}>{inline(t.tokens)}</button>;
        // Navigation is blocked, so this shows the address instead of pretending to be a link.
        return <span key={key} className="link" title={t.href}>{inline(t.tokens)}</span>;
      }
      case "image":
        return <span key={key} className="link" title={t.href}>{t.text || t.href}</span>;
      default:
        return t.raw;
    }
  });
}

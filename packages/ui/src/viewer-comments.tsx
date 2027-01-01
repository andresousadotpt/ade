import type { Image } from "@ade/client";
import { useLayoutEffect, useRef, type KeyboardEvent, type Ref } from "react";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { countOf, LONGEST_COMMENT, type Comment, type Place } from "./image-comments.ts";

/** One image with its comments, in the message or not yet. */
export type Group = { image: Image; comments: (Comment & { added: boolean })[] };
/** A comment that the user writes. Without a key it is a new one. */
export type Writing = { place: Place; text: string; key: number | undefined; /** Grows with each one. */ id: number };

const percent = (value: number) => `${value / 10}%`;
const boxOf = ({ x, y, width, height }: Place) => ({ left: percent(x), top: percent(y), width: percent(width), height: percent(height) });
const isArea = ({ width, height }: Place) => width > 0 || height > 0;

type MarksProps = { layer: Ref<HTMLDivElement>; comments: Comment[]; writing: Writing | undefined; choosing: Place | undefined; cross: { x: number; y: number } | undefined; open: (comment: Comment) => void };

/** Lies over the image, as large as it is on the screen. So the numbers keep their size when the image gets larger. */
export function Marks({ layer, comments, writing, choosing, cross, open }: MarksProps) {
  const place = choosing ?? writing?.place;
  const number = writing && (writing.key === undefined ? comments.length : comments.findIndex(({ key }) => key === writing.key)) + 1;
  return (
    <div ref={layer} className="marks">
      {place && isArea(place) && <div className="shade"><div style={boxOf(place)} /></div>}
      {comments.map((comment, i) => comment.key !== writing?.key && (
        <div key={comment.key} className={isArea(comment) ? "mark area" : "mark"} style={boxOf(comment)}>
          <button type="button" className="number" data-testid="pin" aria-label={`Comment ${i + 1}: ${comment.text}`} title={showHidden(comment.text).text} onPointerDown={(event) => event.stopPropagation()} onClick={() => open(comment)}>{i + 1}</button>
        </div>
      ))}
      {place && <div className={isArea(place) ? "mark area new" : "mark new"} style={boxOf(place)}>{!choosing && <span className="number">{number}</span>}</div>}
      {cross && !writing && <div className="cross" style={{ left: percent(cross.x), top: percent(cross.y) }} />}
    </div>
  );
}

/** The field beside the place. Enter saves, as in the composer. */
export function CommentBox({ box, writing, save, cancel, remove }: { box: Ref<HTMLDivElement>; writing: Writing; save: (text: string) => void; cancel: () => void; remove: (() => void) | undefined }) {
  const field = useRef<HTMLTextAreaElement>(null);
  useLayoutEffect(() => {
    const element = field.current!;
    element.focus();
    element.setSelectionRange(element.value.length, element.value.length);
  }, [writing]);
  const done = () => {
    const text = field.current!.value.trim();
    if (text === "") field.current!.focus();
    else save(text);
  };
  const keyDown = (event: KeyboardEvent) => {
    if (event.nativeEvent.isComposing || event.key !== "Enter" || event.shiftKey || event.target !== field.current) return;
    event.preventDefault();
    done();
  };
  return (
    <div ref={box} className="comment-box" role="group" aria-label="Comment" onKeyDown={keyDown}>
      <textarea ref={field} data-testid="comment-field" aria-label="Comment" placeholder="What should change here?" defaultValue={writing.text} rows={3} maxLength={LONGEST_COMMENT} spellCheck={false} />
      <div>
        {remove && <button type="button" className="icon-button" data-testid="comment-remove" aria-label="Remove comment" title="Remove comment" onClick={remove}><Icon name="remove" size={14} /></button>}
        <span />
        <button type="button" className="refuse" data-testid="comment-cancel" onClick={cancel}>Cancel</button>
        <button type="button" className="secondary" data-testid="comment-save" title="Enter" onClick={done}>{writing.key === undefined ? "Add comment" : "Save"}</button>
      </div>
    </div>
  );
}

/** All comments of the next message, with the ones on this image first. */
export function CommentList({ groups, image, open, add }: { groups: Group[]; image: Image; open: (image: Image, comment: Comment) => void; add: () => void }) {
  const sorted = [...groups].sort((a, b) => Number(b.image.id === image.id) - Number(a.image.id === image.id));
  const left = groups.reduce((sum, { comments }) => sum + comments.filter(({ added }) => !added).length, 0);
  const others = groups.some((group) => group.image.id !== image.id);
  return (
    <aside className="viewer-comments" data-testid="comments" aria-label="Comments">
      <h3>Comments</h3>
      <div>
        {groups.length === 0 && <p>Click a place on the image, or drag over an area. With the keyboard, move the cross with the arrows and press Enter.</p>}
        {sorted.map((group) => (
          <section key={group.image.id}>
            {others && <h4 className="cut">{showHidden(group.image.name || "Image").text}</h4>}
            <ol>
              {group.comments.map((comment, i) => (
                <li key={comment.key}>
                  <button type="button" onClick={() => open(group.image, comment)}>
                    <span className="number">{i + 1}</span>
                    <span>{showHidden(comment.text).text}{comment.added && <small>In your message</small>}</span>
                  </button>
                </li>
              ))}
            </ol>
          </section>
        ))}
      </div>
      {left > 0 && (
        <footer>
          <p>The agent gets the whole image, each place in percent, and your words.</p>
          <button type="button" className="primary" data-testid="comments-add" onClick={add}>Add {countOf(left)} to message</button>
        </footer>
      )}
    </aside>
  );
}

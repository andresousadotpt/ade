import { memo, useRef, useSyncExternalStore } from "react";
import { attach, attachmentsOf, detach, subscribeAttachments, upload } from "./attachments.ts";
import { entry } from "./core.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon, type IconName } from "./icons.tsx";
import { countOf } from "./image-comments.ts";
import { TYPES } from "./image-files.ts";
import { Picture } from "./picture.tsx";
import { openViewer } from "./viewer-store.ts";

export const useAttachments = (draft: string) => useSyncExternalStore(subscribeAttachments, () => attachmentsOf(draft));

/** The images of a message that is not sent yet. `blind` is the name of an agent that can't see images. */
export const Attached = memo(function Attached({ draft, blind }: { draft: string; blind: string | undefined }) {
  const { all, note } = useAttachments(draft);
  if (all.length === 0 && note === "") return null;
  return (
    <div className="attached">
      {all.length > 0 && (
        <ul aria-label="Images">
          {all.map(({ key, name, part, image, problem, preview, comments }) => {
            const words = showHidden(name).text;
            if (image && comments.length > 0) return (
              <li key={key} className="commented" data-testid="commented" data-state="ready">
                <button type="button" title={`Open ${words}`} onClick={() => openViewer({ sessionId: draft, row: -1, nth: 0, id: image.id })} disabled={entry.phone}>
                  <span className="tile">{preview ? <img src={preview} alt="" draggable={false} /> : <Picture from={draft} image={image} width={40} height={40} cut />}</span>
                  <span className="cut">{words}<small>{countOf(comments.length)}</small></span>
                </button>
                <button type="button" className="remove" aria-label={`Remove ${words} and its comments`} onClick={() => detach(draft, [key])}><Icon name="close" size={12} /></button>
              </li>
            );
            return (
              <li key={key} title={problem ?? words} data-state={problem !== undefined ? "failed" : image ? "ready" : "uploading"}>
                {preview ? <img src={preview} alt={words} draggable={false} /> : image ? <Picture from={draft} image={image} width={56} height={56} cut /> : <span className="only-read">{words}</span>}
                {!image && problem === undefined && <progress value={part} aria-label={`Uploading ${words}`} />}
                {problem !== undefined && <button type="button" className="again" aria-label={`${problem}. Upload ${words} again`} onClick={() => upload(draft, key)}>Retry</button>}
                <button type="button" className="remove" aria-label={`Remove ${words}`} onClick={() => detach(draft, [key])}><Icon name="close" size={12} /></button>
              </li>
            );
          })}
        </ul>
      )}
      {note !== "" && <p className="form-note warning" role="alert">{note}</p>}
      {blind !== undefined && all.length > 0 && <p className="form-note" data-testid="blind">{showHidden(blind).text} can't see images. It gets the path of the file.</p>}
    </div>
  );
});

/** On a phone there is a second button, because the system's own list of pictures doesn't always offer the camera. */
export function AttachButtons({ draft, disabled = false }: { draft: string; disabled?: boolean }) {
  return (
    <>
      <PickButton draft={draft} disabled={disabled} icon="clip" name="Attach" testId="attach" />
      {entry.phone && <PickButton draft={draft} disabled={disabled} icon="camera" name="Take a photo" testId="camera" camera />}
    </>
  );
}

function PickButton({ draft, disabled, icon, name, testId, camera = false }: { draft: string; disabled: boolean; icon: IconName; name: string; testId: string; camera?: boolean }) {
  const input = useRef<HTMLInputElement>(null);
  return (
    <>
      <button type="button" className="attach" data-testid={testId} disabled={disabled} aria-label={entry.phone ? name : undefined} onClick={() => input.current!.click()}>
        <Icon name={icon} size={entry.phone ? 20 : 16} />{!entry.phone && name}
      </button>
      <input
        ref={input} type="file" hidden multiple={!camera} accept={TYPES.join()} {...(camera ? { capture: "environment" as const } : {})}
        onChange={({ currentTarget }) => {
          attach(draft, [...(currentTarget.files ?? [])]);
          // The same file can then be chosen again.
          currentTarget.value = "";
        }}
      />
    </>
  );
}

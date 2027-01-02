import type { Image } from "@ade/client";
import { memo, useCallback, useEffect, useSyncExternalStore } from "react";
import { entry } from "./core.ts";
import { showHidden } from "./hidden-characters.ts";
import { aloneSize, columns, MOST_TILES, PAIR, pairLabels, pairShape, SMALL, tileFit } from "./image-layout.ts";
import { pictureOf, retryPicture, subscribePictures, usePictureOf, type Shape } from "./pictures.ts";
import { openViewer } from "./viewer-store.ts";

const words = (text: string) => showHidden(text).text;

/** Draws one image small. What is around it gives it its size, so nothing moves when it arrives. */
export const Picture = memo(function Picture({ from, image, width, height, cut = false }: { /** The session or the draft that it belongs to. */ from: string; image: Image } & Omit<Shape, "cut"> & { cut?: boolean }) {
  const { url, failed } = usePicture(from, image, { width, height, cut });
  if (url) return <img className={cut ? "picture cut-off" : "picture"} src={url} alt="" draggable={false} />;
  return failed ? <span className="picture-failed">Couldn't load. Try again</span> : null;
});

function usePicture(from: string, image: Image, { width, height, cut }: Shape) {
  useEffect(() => usePictureOf(from, image, { width, height, cut }), [from, image.id, width, height, cut]);
  return useSyncExternalStore(subscribePictures, useCallback(() => pictureOf(from, image, { width, height, cut }), [from, image.id, width, height, cut]));
}

type Place = { sessionId: string; row: number };
type TileProps = Place & { image: Image; nth: number; shape: Shape; label?: string | undefined; more?: number; className?: string; style?: React.CSSProperties };

/** A button that opens the viewer. The name is the agent's own text. */
function Tile({ sessionId, row, image, nth, shape, label, more = 0, className = "tile", style }: TileProps) {
  const click = () => {
    if (pictureOf(sessionId, image, shape).failed) retryPicture(sessionId, image, shape);
    else openViewer({ sessionId, row, nth, id: image.id });
  };
  const name = words(image.name) || "Image";
  return (
    <button type="button" className={className} style={style} data-testid="image" data-image={`${row}:${nth}`} title={name} aria-label={more > 0 ? `Open ${name}, and ${more} more` : `Open ${name}`} onClick={click}>
      <Picture from={sessionId} image={image} {...shape} />
      {label && <span className="tile-label">{label}</span>}
      {more > 0 && <span className="tile-more">+{more}</span>}
    </button>
  );
}

const SHAPE = { 2: { width: 332, height: 208 }, 3: { width: 218, height: 136 } } as const;

/** Images that the agent shows. Their places are as large as the style sheet and image-layout.ts say. */
export const ImageGroup = memo(function ImageGroup({ sessionId, row, images }: Place & { images: Image[] }) {
  if (images.length === 1) {
    const image = images[0]!;
    // The width of the chat only makes it smaller.
    const size = aloneSize(image, 440);
    return <Tile sessionId={sessionId} row={row} image={image} nth={0} shape={{ ...size, cut: false }} className="tile alone" style={{ width: size.width, aspectRatio: `${size.width} / ${size.height}` }} />;
  }
  const across = columns(images.length);
  const labels = pairLabels(images);
  if (labels && entry.phone) {
    const width = (PAIR.room - PAIR.gap) / 2;
    const shape = pairShape(images);
    return (
      <div className="pair">
        {images.map((image, nth) => (
          <figure key={nth}>
            <figcaption>{labels[nth]}</figcaption>
            <Tile sessionId={sessionId} row={row} image={image} nth={nth} shape={{ width, height: width * shape, cut: true }} style={{ aspectRatio: `1 / ${shape}` }} />
          </figure>
        ))}
      </div>
    );
  }
  return (
    <div className="tiles" data-across={across}>
      {images.slice(0, MOST_TILES).map((image, nth) => {
        const fit = tileFit(image);
        return (
          <Tile
            key={nth} sessionId={sessionId} row={row} image={image} nth={nth} shape={{ ...SHAPE[across], cut: fit !== "whole" }} className={fit === "whole" ? "tile whole" : "tile"}
            label={labels?.[nth] ?? (fit === "full_page" ? "Full page" : undefined)} more={nth === MOST_TILES - 1 ? images.length - MOST_TILES : 0}
          />
        );
      })}
    </div>
  );
});

/** Small ones: with a message of the user, and below what a tool did. */
export const SmallImages = memo(function SmallImages({ sessionId, row, images }: Place & { images: Image[] }) {
  return (
    <div className="small-images">
      {images.map((image, nth) => <Tile key={nth} sessionId={sessionId} row={row} image={image} nth={nth} shape={{ width: SMALL, height: SMALL, cut: tileFit(image) !== "whole" }} className="tile small" />)}
    </div>
  );
});

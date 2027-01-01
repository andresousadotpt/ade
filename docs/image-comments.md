# Comments on images, and comparing two: contract

It adds to [chat.md](chat.md#images). Mockup [19](design/mockups/ade-19-image-viewer.png).

## Status

Built on 1 January 2027. Tested on Linux with the pretend agent and the pretend server: 3 server tests, 6 unit tests, and 14 checks in the chat suite.

**Not tested yet:** whether real agents find the right place from percent and words, a Mac, and a trackpad.

## Comments

```ts
/** In thousandths of the width and height of the image, from its top left corner. A point has the size 0. */
type ImageComment = { image: string; x: number; y: number; width: number; height: number; text: string }
// From the app
| { type: "prompt"; sessionId; text; images?; files?; comments?: ImageComment[]; when? }
```

- `image` is the id of an image in `images` of the same message. At most 20 comments in one message, each with 1 to 2,000 characters. The place must be inside of the image. Otherwise nothing is sent, and the app gets an `error`.
- `Waiting`, the `user` row and the `user` event get `comments?: ImageComment[]`.
- **The agent gets** each image, and right after it a text with the comments on it. The numbers start at 1 for each image:

  ```text
  Comments of the user on the image "checkout-after.png" (390 × 844 pixels). The places are in percent of its width and height, from its top left corner.
  1. The point at the right, 97.4% across and 55.2% down: Say that the total includes tax.
  2. The area at the bottom, from 3.3% to 96.3% across and from 88.2% to 96.7% down: Make both buttons look the same.
  ```

- ADE sends no cut-out of the area, because the server never decodes pixels.
- A search finds the words of a comment.

## In the viewer

- **Comment** in the header, or `C`. A click chooses a point, and dragging chooses an area. The rest of the image gets darker, and a field opens beside the place. Enter saves, and Shift+Enter starts a new line.
- **With the keyboard:** the arrows move a cross, Shift and the arrows make an area from there, and Enter opens the field.
- Comments have a number on the image and stand in a list at the right. A click on the number or in the list opens it again, to change or remove it. The places stay at every zoom level, because they are parts of the image.
- **Add 2 comments to message** puts them into the composer, with their images, and closes the viewer. Until then they wait in the viewer, also when it is closed and opened again, until the app closes.
- In the composer, an image with comments is a chip with its name and "2 comments". A click opens the viewer at this image. Removing the chip removes its comments.
- The sent message shows the words of each comment with its number below the images.
- Escape leaves one thing at a time: the field, the comments, the viewer. Escape and **Cancel** throw away what is in the field. Everything else that leads away from it saves it.
- Only for sessions with an agent, and not on the phone yet. A phone shows the comments that were sent.

## Comparing two images

- **Compare** in the header, or `D`, when the session has two images. The second image is the one that the agent called "before", or the last one before it with the same name, or its neighbour. The strip and the arrow keys choose another one.
- **Side by side**, or **Slider** with one image over the other. Tall images start side by side, and wide ones with the slider. What the user chose last is used for the next ones, until the app closes.
- The older image is always at the left. Zoom and position are the same for both. Images of different sizes are put together at their top left corner, and the viewer says which sizes they have.
- The slider can be dragged. With the keyboard: arrows, Home and End while it has the focus, and it gets it when it appears.

## Test ids

`viewer-comment`, `viewer-compare`, `compare-side`, `compare-slider`, `slider`, `pin`, `comment-field`, `comment-save`, `comment-cancel`, `comments`, `comment-remove`, `comments-add`.

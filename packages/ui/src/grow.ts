/** Safari 17 can't grow a field with its text by itself. */
export const grow = CSS.supports("field-sizing", "content") ? () => {} : (field: HTMLTextAreaElement) => {
  field.style.height = "auto";
  field.style.height = `${field.scrollHeight}px`;
};

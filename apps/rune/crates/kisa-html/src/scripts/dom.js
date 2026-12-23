// Reads of the message's document that the message cannot answer for itself.
//
// A form's or an image's `name` becomes a property of the document, and a
// field's name one of its form, ahead of the real one: after `<img
// name="body">`, `document.body` is that image. So anything a document or a
// form is asked is asked through the prototype that defines it.

const readFrom = (prototype, property, target) =>
  Object.getOwnPropertyDescriptor(prototype, property).get.call(target);

const selectAll = (selector) =>
  Document.prototype.querySelectorAll.call(document, selector);

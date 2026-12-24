// Run by weight.rs with `osascript -l JavaScript`: recognizes the text on a PDF's first page with
// macOS Vision and prints it as JSON, each piece with its left edge and vertical middle (0 to 1).
ObjC.import("PDFKit");
ObjC.import("Vision");

function run(argv) {
  const doc = $.PDFDocument.alloc.initWithURL($.NSURL.fileURLWithPath(argv[0]));
  if (doc.isNil() || doc.pageCount < 1) throw new Error("not a readable PDF");
  const page = doc.pageAtIndex(0);
  const box = page.boundsForBox($.kPDFDisplayBoxMediaBox);
  const size = $.NSMakeSize(2400, (box.size.height * 2400) / box.size.width);
  const image = page.thumbnailOfSizeForBox(size, $.kPDFDisplayBoxMediaBox);
  const request = $.VNRecognizeTextRequest.alloc.init;
  request.recognitionLevel = 0; // accurate
  request.usesLanguageCorrection = false;
  const handler = $.VNImageRequestHandler.alloc.initWithDataOptions(image.TIFFRepresentation, $());
  if (!handler.performRequestsError($([request]), null)) throw new Error("text recognition failed");
  const pieces = [];
  for (let i = 0; i < request.results.count; i++) {
    const found = request.results.objectAtIndex(i);
    const b = found.boundingBox;
    pieces.push({
      text: ObjC.unwrap(found.topCandidates(1).objectAtIndex(0).string),
      x: b.origin.x,
      y: 1 - b.origin.y - b.size.height / 2,
    });
  }
  return JSON.stringify(pieces);
}

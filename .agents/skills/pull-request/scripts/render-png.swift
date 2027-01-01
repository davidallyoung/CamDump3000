// Render a local, self-contained diagram at its declared pixel dimensions.
import AppKit

let args = CommandLine.arguments
guard args.count == 3, args[1].hasSuffix(".svg"), args[2].hasSuffix(".png"),
      let diagram = NSImage(contentsOfFile: args[1]),
      let image = diagram.cgImage(forProposedRect: nil, context: nil, hints: nil),
      let png = NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])
else {
    fputs("Expected a readable SVG diagram and a new PNG path.\n", stderr)
    exit(1)
}
do {
    try png.write(to: URL(fileURLWithPath: args[2]), options: .withoutOverwriting)
} catch {
    fputs("Could not save PNG: \(error)\n", stderr)
    exit(1)
}

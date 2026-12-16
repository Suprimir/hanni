// Printable PDF service for Hanni. Reads one request on stdin and writes the
// PDF to stdout: no file, URL, network or script access. Resources are limited
// to the images supplied in the request.
#include <QBuffer>
#include <QGuiApplication>
#include <QImage>
#include <QImageReader>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QPageLayout>
#include <QPageSize>
#include <QPdfWriter>
#include <QTextDocument>
#include <QtEndian>
#include <iostream>
#include <sys/resource.h>
#include <unistd.h>

namespace {
// Never load anything beyond the resources added from the request.
struct Document : QTextDocument {
  QVariant loadResource(int, const QUrl &) override { return {}; }
};

bool read(QByteArray &out, qint64 n) {
  if (n < 0 || n > (256LL << 20))
    return false;
  out.resize(n);
  return n == 0 || std::cin.read(out.data(), n);
}
} // namespace

int main(int argc, char **argv) {
  qputenv("QT_QPA_PLATFORM", "offscreen");
  rlimit limit{3072ULL << 20, 3072ULL << 20};
  setrlimit(RLIMIT_AS, &limit);
  alarm(290);
  QGuiApplication app(argc, argv);

  quint32 header;
  if (!std::cin.read(reinterpret_cast<char *>(&header), 4))
    return 1;
  QByteArray json;
  auto size = qFromBigEndian(header);
  if (size > (1u << 20) || !read(json, size))
    return 1;
  auto request = QJsonDocument::fromJson(json).object();
  QByteArray html;
  if (!read(html, request["html"].toInteger(-1)))
    return 1;

  QPageSize::PageSizeId paper;
  auto name = request["paper"].toString();
  if (name == "a4")
    paper = QPageSize::A4;
  else if (name == "letter")
    paper = QPageSize::Letter;
  else if (name == "a5")
    paper = QPageSize::A5;
  else
    return 2;
  auto margin = request["margin"].toDouble(-1);
  auto font = request["font"].toDouble(-1);
  if (!(margin >= 0 && margin <= 50 && font >= 6 && font <= 36))
    return 2;

  Document doc;
  auto sizes = request["images"].toArray();
  if (sizes.size() > 5000)
    return 2;
  for (int i = 0; i < sizes.size(); ++i) {
    QByteArray data;
    if (!read(data, sizes[i].toInteger(-1)))
      return 1;
    QBuffer buffer(&data);
    buffer.open(QIODevice::ReadOnly);
    QImageReader reader(&buffer);
    auto format = reader.format();
    if (format != "png" && format != "jpeg" && format != "gif")
      continue;
    reader.setAllocationLimit(512);
    auto image = reader.read();
    if (image.isNull())
      continue;
    doc.addResource(QTextDocument::ImageResource,
                    QUrl(QString("hanni:i%1").arg(i)), QVariant::fromValue(image));
  }

  QFont base("serif");
  base.setPointSizeF(font);
  doc.setDefaultFont(base);
  doc.setDocumentMargin(0);
  doc.setHtml(QString::fromUtf8(html));

  QByteArray pdf;
  QBuffer sink(&pdf);
  sink.open(QIODevice::WriteOnly);
  QPdfWriter writer(&sink);
  writer.setPageSize(QPageSize(paper));
  writer.setPageMargins(QMarginsF(margin, margin, margin, margin),
                        QPageLayout::Millimeter);
  writer.setResolution(300);
  writer.setTitle(request["title"].toString().left(512));
  writer.setCreator("Hanni");
  auto escape = [](QString s) { return s.left(512).toHtmlEscaped(); };
  auto author = escape(request["author"].toString());
  writer.setDocumentXmpMetadata(
      QString("<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF "
              "xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">"
              "<rdf:Description xmlns:dc=\"http://purl.org/dc/elements/1.1/\">"
              "<dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">%1</rdf:li></rdf:Alt></dc:title>"
              "<dc:creator><rdf:Seq><rdf:li>%2</rdf:li></rdf:Seq></dc:creator>"
              "</rdf:Description></rdf:RDF></x:xmpmeta>")
          .arg(escape(request["title"].toString()), author)
          .toUtf8());
  doc.print(&writer);
  sink.close();
  if (pdf.isEmpty() || !pdf.startsWith("%PDF-"))
    return 3;
  if (fwrite(pdf.constData(), pdf.size(), 1, stdout) != 1 || fflush(stdout))
    return 1;
  return 0;
}
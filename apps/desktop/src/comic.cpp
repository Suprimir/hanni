// Read-only comic service. No extraction, file paths, scripts or external
// resources.
#include <QBuffer>
#include <QCache>
#include <QCollator>
#include <QCoreApplication>
#include <QImageReader>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QPainter>
#include <QXmlStreamReader>
#include <QtEndian>
#include <algorithm>
#include <archive.h>
#include <archive_entry.h>
#include <cmath>
#include <iostream>
#include <memory>
#include <sys/resource.h>
#include <unistd.h>

using Object = QJsonObject;
using Array = QJsonArray;
static constexpr int Position = 1000000000;

static bool send(const Object &obj, const QImage &image = {}) {
  auto data = QJsonDocument(obj).toJson(QJsonDocument::Compact);
  auto len = qToBigEndian(quint32(data.size()));
  if (fwrite(&len, 4, 1, stdout) != 1 ||
      fwrite(data.data(), data.size(), 1, stdout) != 1)
    return false;
  if (!image.isNull() &&
      fwrite(image.constBits(), image.sizeInBytes(), 1, stdout) != 1)
    return false;
  return !fflush(stdout);
}

struct Page {
  QString name;
  QByteArray data, format;
  QSize size;
  QImage decode() const {
    QBuffer buffer;
    buffer.setData(data);
    buffer.open(QIODevice::ReadOnly);
    QImageReader reader(&buffer, format);
    reader.setAutoDetectImageFormat(false);
    auto image = reader.read();
    if (image.isNull() || image.size() != size)
      exit(3);
    return image;
  }
};

struct Comic {
  QList<Page> pages;
  QString title, author;
  bool rtl = false;
  void metadata(const QByteArray &bytes) {
    QXmlStreamReader xml(bytes);
    xml.setEntityExpansionLimit(512);
    if (!xml.readNextStartElement() || xml.name() != u"ComicInfo")
      return;
    while (xml.readNextStartElement()) {
      auto key = xml.name().toString();
      auto value = xml.readElementText(QXmlStreamReader::SkipChildElements)
                       .simplified()
                       .left(512);
      if (key == "Title")
        title = value;
      if (key == "Writer")
        author = value;
      if (key == "Manga")
        rtl = value.compare("YesAndRightToLeft", Qt::CaseInsensitive) == 0;
    }
  }
  bool open(const QByteArray &data) {
    std::unique_ptr<archive, decltype(&archive_read_free)> file(
        archive_read_new(), archive_read_free);
    auto *a = file.get();
    if (!a)
      return false;
    archive_read_support_format_zip(a);
    archive_read_support_format_rar(a);
    archive_read_support_format_rar5(a);
    if (archive_read_open_memory(a, data.constData(), data.size()) !=
        ARCHIVE_OK)
      return false;
    archive_entry *entry = nullptr;
    int status, count = 0;
    qint64 total = 0;
    while ((status = archive_read_next_header(a, &entry)) == ARCHIVE_OK) {
      auto path = archive_entry_pathname_utf8(entry);
      if (!path)
        path = archive_entry_pathname(entry);
      if (!path || ++count > 15000 || archive_entry_is_encrypted(entry) > 0)
        return false;
      QString name = QString::fromUtf8(path).replace('\\', '/');
      if (name.size() > 2048 || name.startsWith('/') ||
          name.split('/').contains(".."))
        return false;
      if (archive_entry_filetype(entry) == AE_IFDIR)
        continue;
      if (archive_entry_filetype(entry) != AE_IFREG ||
          archive_entry_hardlink(entry))
        return false;
      auto size = archive_entry_size(entry);
      if (size < 0 || size > (64 << 20) || (total += size) > (512LL << 20))
        return false;
      auto base = name.section('/', -1);
      if (base.startsWith('.') || name.startsWith("__MACOSX/"))
        continue;
      bool info = base.compare("ComicInfo.xml", Qt::CaseInsensitive) == 0;
      auto format = base.section('.', -1).toLower().toLatin1();
      if (format == "jpg")
        format = "jpeg";
      if (!info && format != "jpeg" && format != "png" && format != "webp" &&
          format != "gif")
        continue;
      if (!size || (info && size > (1 << 20)))
        return false;
      QByteArray bytes(size, Qt::Uninitialized);
      if (archive_read_data(a, bytes.data(), size) != size)
        return false;
      char extra;
      if (archive_read_data(a, &extra, 1) != 0)
        return false;
      if (info) {
        metadata(bytes);
        continue;
      }
      QBuffer buffer(&bytes);
      buffer.open(QIODevice::ReadOnly);
      QImageReader reader(&buffer, format);
      reader.setAutoDetectImageFormat(false);
      QSize dims = reader.size();
      if (dims.isEmpty() || dims.width() > 32000 || dims.height() > 32000 ||
          qint64(dims.width()) * dims.height() > 40000000 ||
          pages.size() >= 10000)
        return false;
      pages.append({name, std::move(bytes), format, dims});
    }
    if (status != ARCHIVE_EOF || pages.isEmpty())
      return false;
    QCollator order(QLocale(QLocale::English));
    order.setNumericMode(true);
    order.setCaseSensitivity(Qt::CaseInsensitive);
    std::stable_sort(pages.begin(), pages.end(),
                     [&](const Page &x, const Page &y) {
                       return order.compare(x.name, y.name) < 0;
                     });
    return true;
  }
  // Cost units are KiB, independent of how many pages the strip contains.
  QCache<int, QImage> cache{192 << 10};
  const QImage &image(int i) {
    if (auto *hit = cache.object(i))
      return *hit;
    auto *img = new QImage(pages[i].decode());
    if (!cache.insert(i, img, std::max(1, int(img->sizeInBytes() / 1024))))
      exit(3);
    return *img;
  }
  bool paint(const Object &q) {
    auto op = q["op"].toString();
    if (op == "preview")
      return send({{"boxes", Array{}}});
    int w = q["w"].toInt(), h = q["h"].toInt(), i = q["section"].toInt();
    int n = pages.size();
    if (w < 120 || w > 4096 || h < 100 || h > 4096 || i < 0 || i >= n)
      return false;
    QImage frame(w, h, QImage::Format_RGBA8888);
    frame.fill(QColor(30, 31, 33));
    QPainter painter(&frame);
    painter.setRenderHint(QPainter::SmoothPixmapTransform);
    auto style = q["style"].toArray();
    bool fit = style[1].toInt() == 1, reverse = style[4].toInt() == 1;
    bool spread = fit && style[5].toInt() == 1 && i > 0 && i + 1 < n;
    int zoom = std::clamp(style[2].toInt(), 10, 300), pan = 0;
    double fraction = 0;
    bool bottom = true;
    if (fit) {
      double ratio = double(pages[i].size.width()) / pages[i].size.height();
      double other = spread ? double(pages[i + 1].size.width()) /
                                  pages[i + 1].size.height()
                            : 0;
      double height = std::min(h - 12., (w - 16.) / (ratio + other));
      double left = (w - height * (ratio + other)) / 2.,
             top = (h - height) / 2.;
      painter.drawImage(QRectF(left + (reverse ? other * height : 0), top,
                               ratio * height, height),
                        image(i));
      if (spread)
        painter.drawImage(QRectF(left + (reverse ? 0 : ratio * height), top,
                                 other * height, height),
                          image(i + 1));
      zoom = std::max(1, int(std::round(ratio * height * 100 / w)));
    } else {
      double width = w * zoom / 100.;
      auto height = [&](int k) {
        auto s = pages[k].size;
        return std::max(1., std::round(width * s.height() / s.width()));
      };
      int limit = std::max(0, int(std::ceil((width - w) / 2)));
      pan =
          std::clamp(style[3].toInt() + (op == "pan" ? q["delta"].toInt() : 0),
                     -limit, limit);
      double offset =
          height(i) *
          std::clamp((q["anchor"].toInt() - double(Position)) / 1000000., 0.,
                     1.);
      if (op == "scroll")
        offset += q["delta"].toInt();
      if (op == "last")
        offset = height(i) - h;
      while (offset < 0 && i > 0)
        offset += height(--i);
      while (offset >= height(i) && i + 1 < n)
        offset -= height(i++);
      offset = std::max(0., offset);
      // Clamp the final viewport without inserting seams between webtoon
      // strips.
      double remaining = -offset;
      for (int k = i; k < n && remaining <= h + 0.5; k++)
        remaining += height(k);
      if (remaining < h && (op == "scroll" || op == "last")) {
        offset -= h - remaining;
        while (offset < 0 && i > 0)
          offset += height(--i);
        offset = std::max(0., offset);
      }
      if (i == n - 1)
        offset = std::min(offset, std::max(0., height(i) - h));
      fraction = offset / height(i);
      double y = -offset;
      for (int k = i; k < n && y < h; k++) {
        double ph = height(k);
        // Clip in source coordinates even for very tall strips.
        double start = std::max(0., -y), end = std::min(ph, h - y);
        auto s = pages[k].size;
        painter.drawImage(
            QRectF((w - width) / 2 - pan, y + start, width, end - start),
            image(k),
            QRectF(0, start * s.height() / ph, s.width(),
                   (end - start) * s.height() / ph));
        y += ph;
      }
      bottom = remaining <= h + 0.5;
    }
    painter.end();
    return send({{"section", i},
                 {"page", i + 1},
                 {"count", n},
                 {"widthPercent", zoom},
                 {"pan", pan},
                 {"anchor", Position + int(std::round(fraction * 1000000))},
                 {"top", fraction == 0},
                 {"bottom", bottom},
                 {"text", pages[i].name},
                 {"visible", Array{}},
                 {"boxes", Array{}}},
                frame);
  }
};

int main(int argc, char **argv) {
  QCoreApplication app(argc, argv);
  rlimit limit{1536ULL << 20, 1536ULL << 20};
  if (setrlimit(RLIMIT_AS, &limit))
    return 1;
  alarm(40);
  QImageReader::setAllocationLimit(160);
  quint32 header;
  if (!std::cin.read(reinterpret_cast<char *>(&header), 4))
    return 1;
  auto n = qFromBigEndian(header);
  if (n > (256u << 20))
    return 1;
  QByteArray data(n, Qt::Uninitialized);
  Comic comic;
  if (!std::cin.read(data.data(), n) || !comic.open(data))
    return 2;
  data.clear();
  auto args = app.arguments();
  auto mode = args.value(1);
  if (mode == "info") {
    comic.image(0);
    return !send({{"pages", int(comic.pages.size())},
                  {"title", comic.title},
                  {"author", comic.author},
                  {"rtl", comic.rtl}});
  }
  if (mode == "raw") {
    // Stream the decoded-validated pages in reading order for conversion.
    // GIF is re-encoded as PNG so the converter only handles three codecs.
    alarm(0);
    if (!send({{"pages", int(comic.pages.size())},
               {"title", comic.title},
               {"author", comic.author},
               {"rtl", comic.rtl}}))
      return 3;
    for (const auto &p : comic.pages) {
      QByteArray out = p.data, format = p.format;
      if (format == "gif") {
        out.clear();
        QBuffer buffer(&out);
        buffer.open(QIODevice::WriteOnly);
        if (!p.decode().save(&buffer, "PNG"))
          return 3;
        format = "png";
      }
      if (!send({{"name", p.name},
                 {"format", QString::fromLatin1(format)},
                 {"w", p.size.width()},
                 {"h", p.size.height()},
                 {"len", int(out.size())}}) ||
          fwrite(out.constData(), out.size(), 1, stdout) != 1 || fflush(stdout))
        return 3;
    }
    return 0;
  }
  if (mode == "cover" || mode == "thumb") {
    int start = args.value(2).toInt();
    bool cover = mode == "cover";
    for (int i = start;
         i < std::min(start + (cover ? 1 : 6), int(comic.pages.size())); i++) {
      auto img = comic.image(i)
                     .scaled(cover ? 380 : 144, cover ? 570 : 182,
                             Qt::KeepAspectRatio, Qt::SmoothTransformation)
                     .convertToFormat(QImage::Format_RGBA8888);
      if (img.isNull() || !send({{"w", img.width()}, {"h", img.height()}}, img))
        return 3;
    }
    return 0;
  }
  while (true) {
    alarm(0);
    std::string line;
    if (!std::getline(std::cin, line) || line.size() > (4 << 20))
      return 0;
    alarm(20);
    if (!comic.paint(
            QJsonDocument::fromJson(QByteArray::fromStdString(line)).object()))
      return 4;
  }
}
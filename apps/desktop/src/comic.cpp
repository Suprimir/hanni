// Read-only comic service. No extraction, file paths, scripts or external
// resources.
#include "helper_io.h"
#include <QBuffer>
#include <QCache>
#include <QCollator>
#include <QCoreApplication>
#include <QFile>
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
#ifdef __GLIBC__
#include <malloc.h>
#endif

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
  int entry;
  static QSize dimensions(const QByteArray &bytes, const QByteArray &format) {
    QBuffer buffer;
    buffer.setData(bytes);
    buffer.open(QIODevice::ReadOnly);
    QImageReader reader(&buffer, format);
    reader.setAutoDetectImageFormat(false);
    QSize dims = reader.size();
    if (dims.isEmpty() || dims.width() > 32000 || dims.height() > 32000 ||
        qint64(dims.width()) * dims.height() > 40000000)
      return {};
    return dims;
  }
  QImage decode(const QByteArray &bytes) const {
    QBuffer buffer;
    buffer.setData(bytes);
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
  // Large ZIPs keep only the archive and page index. Reuse a forward
  // cursor for sequential reading; backward jumps restart at the directory.
  using Archive = std::unique_ptr<archive, decltype(&archive_read_free)>;
  QByteArray source;
  Archive cursor{nullptr, archive_read_free};
  int current = 0;

  static QByteArray readEntry(archive *a, qint64 size) {
    if (size <= 0 || size > (64 << 20))
      return {};
    QByteArray bytes(size, Qt::Uninitialized);
    char extra;
    if (archive_read_data(a, bytes.data(), size) != size ||
        archive_read_data(a, &extra, 1) != 0)
      return {};
    return bytes;
  }

  QByteArray contents(const Page &page) {
    if (!page.data.isEmpty())
      return page.data;
    if (!cursor || current >= page.entry) {
      cursor.reset(archive_read_new());
      if (!cursor)
        exit(3);
      archive_read_support_format_zip(cursor.get());
      if (archive_read_open_memory(cursor.get(), source.constData(),
                                   source.size()) != ARCHIVE_OK)
        exit(3);
      current = 0;
    }
    archive_entry *entry = nullptr;
    while (current < page.entry) {
      if (archive_read_next_header(cursor.get(), &entry) != ARCHIVE_OK)
        exit(3);
      ++current;
    }
    auto bytes = readEntry(cursor.get(), archive_entry_size(entry));
    if (bytes.isEmpty())
      exit(3);
    return bytes;
  }

  bool open(const QByteArray &data, bool reading) {
    const bool zip = data.startsWith("PK\x03\x04");
    if (!zip && data.size() > (256 << 20))
      return false;
    // Verified ZIPs are seekable. Index names now; read the actual page
    // and check its dimensions on first use, including after a saved jump.
    if (reading && zip)
      source = data;
    const qint64 unpackedLimit = zip ? (2LL << 30) : (512LL << 20);
    Archive file(archive_read_new(), archive_read_free);
    auto *a = file.get();
    if (!a)
      return false;
    if (zip) {
      archive_read_support_format_zip(a);
    } else {
      archive_read_support_format_rar(a);
      archive_read_support_format_rar5(a);
    }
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
      if (size < 0 || size > (64 << 20) || (total += size) > unpackedLimit)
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
      if (!info && pages.size() >= 10000)
        return false;
      if (reading && zip && !info) {
        pages.append({name, {}, format, {}, count});
        continue;
      }
      auto bytes = readEntry(a, size);
      if (bytes.isEmpty())
        return false;
      if (info) {
        metadata(bytes);
        continue;
      }
      auto dims = Page::dimensions(bytes, format);
      if (dims.isEmpty())
        return false;
      if (zip && source.isEmpty() && total > (64 << 20)) {
        source = data;
        for (auto &page : pages)
          page.data.clear();
      }
      pages.append(
          {name, source.isEmpty() ? bytes : QByteArray{}, format, dims, count});
    }
    if (status != ARCHIVE_EOF || pages.isEmpty())
      return false;
    QCollator order{QLocale(QLocale::English)};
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
    auto &page = pages[i];
    auto bytes = contents(page);
    if (page.size.isEmpty()) {
      page.size = Page::dimensions(bytes, page.format);
      if (page.size.isEmpty())
        exit(3);
    }
    // QCache normally evicts *after* allocation. Make room before decoding
    // a large spread, when both the compressed page and viewport are live.
    const auto budget = cache.maxCost();
    const auto reserve =
        (qint64(page.size.width()) * page.size.height() * 4 + 1023) / 1024;
    if (cache.totalCost() + reserve > budget) {
      cache.setMaxCost(std::max<qsizetype>(0, budget - reserve));
      cache.setMaxCost(budget);
    }
    auto *img = new QImage(page.decode(bytes));
    if (!cache.insert(i, img, std::max(1, int(img->sizeInBytes() / 1024))))
      exit(3);
    return *img;
  }
  QSize dimensions(int i) {
    if (pages[i].size.isEmpty())
      image(i);
    return pages[i].size;
  }
  bool thumbnails(int start, bool cover) {
    if (start < 0 || start >= pages.size())
      return false;
    for (int i = start;
         i < std::min(start + (cover ? 1 : 6), int(pages.size())); i++) {
      auto img = image(i)
                     .scaled(cover ? 380 : 144, cover ? 570 : 182,
                             Qt::KeepAspectRatio, Qt::SmoothTransformation)
                     .convertToFormat(QImage::Format_RGBA8888);
      if (img.isNull() || !send({{"w", img.width()}, {"h", img.height()}}, img))
        return false;
    }
    return true;
  }
  // A page prepared for text recognition: about 1900 pixels wide, with small
  // scans enlarged at most twice and tall strips bounded in total size.
  bool pixels(int i) {
    if (i < 0 || i >= pages.size())
      return false;
    auto size = dimensions(i);
    double w = size.width(), h = size.height();
    double scale =
        std::min({2., 1900 / w, std::sqrt(16000000 / (w * h)), 30000 / h});
    auto img = image(i)
                   .scaled(std::max(1, int(w * scale)),
                           std::max(1, int(h * scale)), Qt::IgnoreAspectRatio,
                           Qt::SmoothTransformation)
                   .convertToFormat(QImage::Format_RGBA8888);
    return !img.isNull() &&
           send({{"w", img.width()}, {"h", img.height()}}, img);
  }
  bool paint(const Object &q) {
    auto op = q["op"].toString();
    if (op == "pixels")
      return pixels(q["section"].toInt(-1));
    if (op == "thumb")
      return thumbnails(q["section"].toInt(-1), false);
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
    // Where each visible page sits in the frame, for text and highlights.
    Array placed;
    auto place = [&](int page, const QRectF &r) {
      placed.append(
          Array{page, Array{r.x(), r.y(), r.width(), r.height()}});
    };
    if (fit) {
      auto ratioOf = [&](int k) {
        auto size = dimensions(k);
        return double(size.width()) / size.height();
      };
      double ratio = ratioOf(i);
      double other = spread ? ratioOf(i + 1) : 0;
      double height = std::min(h - 12., (w - 16.) / (ratio + other));
      double left = (w - height * (ratio + other)) / 2.,
             top = (h - height) / 2.;
      QRectF first(left + (reverse ? other * height : 0), top, ratio * height,
                   height);
      painter.drawImage(first, image(i));
      place(i, first);
      if (spread) {
        QRectF second(left + (reverse ? 0 : ratio * height), top,
                      other * height, height);
        painter.drawImage(second, image(i + 1));
        place(i + 1, second);
      }
      zoom = std::max(1, int(std::round(ratio * height * 100 / w)));
    } else {
      double width = w * zoom / 100.;
      auto height = [&](int k) {
        auto s = dimensions(k);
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
      // A page beginning exactly at the lower edge is not visible.
      // Its index alone tells us whether more content follows.
      int endPage = i;
      while (endPage < n && remaining < h)
        remaining += height(endPage++);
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
        place(k, QRectF((w - width) / 2 - pan, y, width, ph));
        y += ph;
      }
      bottom = endPage == n && remaining <= h + 0.5;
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
                 {"placed", placed},
                 {"boxes", Array{}}},
                frame);
  }
};

int main(int argc, char **argv) {
#ifdef __GLIBC__
  // Qt's scaling threads otherwise reserve a separate 64 MiB arena each.
  // Those reservations count against the address-space limit even when idle.
  mallopt(M_ARENA_MAX, 1);
#endif
  QCoreApplication app(argc, argv);
  if (!limitMemory(1536ULL << 20))
    return 1;
  deadline(40);
  QImageReader::setAllocationLimit(160);
  auto args = app.arguments();
  auto mode = args.value(1);
  QFile file;
  QByteArray data;
  if (mode == "import") {
    // Map only the inherited, read-only CBZ during review. A platform
    // without file mapping can still use the bounded read path.
    auto size = args.value(2).toLongLong();
    if (size < 4 || size > (1LL << 30) ||
        !file.open(stdin, QIODevice::ReadOnly) || file.size() != size)
      return 1;
    if (auto *mapped = file.map(0, size))
      data =
          QByteArray::fromRawData(reinterpret_cast<const char *>(mapped), size);
    else
      data = file.read(size);
    if (data.size() != size || !data.startsWith("PK\x03\x04"))
      return 1;
  } else {
    quint32 header;
    if (!std::cin.read(reinterpret_cast<char *>(&header), 4))
      return 1;
    auto n = qFromBigEndian(header);
    if (n > (1u << 30))
      return 1;
    // resize() rounds capacity up to a power of two, wasting hundreds of
    // MiB of the helper's address space for large archives.
    data = QByteArray(n, Qt::Uninitialized);
    if (!std::cin.read(data.data(), n))
      return 2;
  }
  Comic comic;
  // Rust hashes each chunk as it is sent. Never parse unverified bytes.
  const bool reading = mode == "reader";
  if (reading && std::cin.get() != 1)
    return 2;
  if (!comic.open(data, reading))
    return 2;
  data.clear();
  if (reading || mode == "info" || mode == "import") {
    if (!reading)
      comic.image(0);
    if (!send({{"pages", int(comic.pages.size())},
               {"title", comic.title},
               {"author", comic.author},
               {"rtl", comic.rtl}}))
      return 3;
    if (mode == "info")
      return 0;
    if (mode == "import")
      mode = "cover";
  }
  if (mode == "raw") {
    // Stream the decoded-validated pages in reading order for conversion.
    // GIF is re-encoded as PNG so the converter only handles three codecs.
    deadline(0);
    if (!send({{"pages", int(comic.pages.size())},
               {"title", comic.title},
               {"author", comic.author},
               {"rtl", comic.rtl}}))
      return 3;
    for (const auto &p : comic.pages) {
      QByteArray out = comic.contents(p), format = p.format;
      if (format == "gif") {
        auto image = p.decode(out);
        out.clear();
        QBuffer buffer(&out);
        buffer.open(QIODevice::WriteOnly);
        if (!image.save(&buffer, "PNG"))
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
    bool cover = mode == "cover";
    int start = cover ? 0 : args.value(2).toInt();
    return comic.thumbnails(start, cover) ? 0 : 3;
  }
  while (true) {
    deadline(0);
    std::string line;
    if (!std::getline(std::cin, line) || line.size() > (4 << 20))
      return 0;
    deadline(20);
    if (!comic.paint(
            QJsonDocument::fromJson(QByteArray::fromStdString(line)).object()))
      return 4;
  }
}
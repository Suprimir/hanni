// Windows peer of kindle.c. One WPD connection per command, binary pipes only.
// Never derive a filesystem path from a device name or log PnP identifiers.
#define NOMINMAX
#include <windows.h>
#include <PortableDeviceApi.h>
#include <PortableDevice.h>
#include <cfgmgr32.h>
#include <initguid.h>
#include <devpkey.h>
#include <wrl/client.h>
#include <bcrypt.h>
#include <fcntl.h>
#include <io.h>
#include <algorithm>
#include <array>
#include <cwctype>
#include <atomic>
#include <iostream>
#include <memory>
#include <optional>
#include <string>
#include <vector>

using Microsoft::WRL::ComPtr;
using std::string;
using std::wstring;
using Values = ComPtr<IPortableDeviceValues>;
using Bytes = std::vector<BYTE>;
using Size = ULONGLONG;
constexpr size_t MiB = 1024 * 1024;
enum Result {
    Ok,
    Absent,
    Multiple,
    Busy,
    Storage,
    List,
    Changed,
    Conflict,
    Full,
    Uncertain,
    Invalid,
    Same
};

static void require(bool ok, Result failure = Uncertain) {
    if (!ok)
        throw failure;
}
static void check(HRESULT hr, Result failure = Uncertain) { require(SUCCEEDED(hr), failure); }
template <class T> static ComPtr<T> create(REFCLSID cls) {
    ComPtr<T> value;
    check(CoCreateInstance(cls, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&value)), Busy);
    return value;
}
static wstring take(PWSTR raw) {
    std::unique_ptr<wchar_t, decltype(&CoTaskMemFree)> ptr(raw, CoTaskMemFree);
    require(raw != nullptr, List);
    return raw;
}
static string utf8(const wstring &s) {
    int n = WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, s.c_str(), -1, nullptr, 0, nullptr,
                                nullptr);
    require(n > 1, List);
    string text(n, '\0');
    require(WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, s.c_str(), -1, text.data(), n,
                                nullptr, nullptr) == n,
            List);
    text.pop_back();
    return text;
}
static wstring wide(const string &s) {
    require(!s.empty() && s.find('\0') == string::npos, Invalid);
    wstring text(s.size(), L' ');
    int n = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, s.data(), int(s.size()), text.data(),
                                int(text.size()));
    require(n > 0, Invalid);
    text.resize(n);
    return text;
}
static wstring normalized(const wstring &s) {
    int n = NormalizeString(NormalizationC, s.c_str(), -1, nullptr, 0);
    require(n > 0, List);
    wstring text(n, L' ');
    n = NormalizeString(NormalizationC, s.c_str(), -1, text.data(), n);
    require(n > 0, List);
    text.resize(n - 1);
    return text;
}
static bool matches(const wstring &a, const wstring &b) {
    int result = CompareStringOrdinal(normalized(a).c_str(), -1, normalized(b).c_str(), -1, TRUE);
    require(result != 0, List);
    return result == CSTR_EQUAL;
}
static bool document(const wstring &name) {
    if (name.size() < 5 || name.front() == '.' || utf8(name).size() > 240 ||
        name.find_first_of(L"\\/:*?\"<>|") != wstring::npos)
        return false;
    for (auto c : name)
        if (iswcntrl(c) || (c >= 0x7f && c <= 0x9f) || (c >= 0x200b && c <= 0x200f) ||
            (c >= 0x2028 && c <= 0x202e) || (c >= 0x2060 && c <= 0x206f) || c == 0xfeff)
            return false;
    auto pos = name.rfind('.');
    return pos != wstring::npos &&
           (matches(name.substr(pos), L".txt") || matches(name.substr(pos), L".azw3"));
}

static string digest(const BYTE *data, size_t size) {
    std::array<BYTE, 32> hash{};
    require(BCryptHash(BCRYPT_SHA256_ALG_HANDLE, nullptr, 0, const_cast<BYTE *>(data), ULONG(size),
                       hash.data(), 32) == 0);
    string result;
    constexpr char hex[] = "0123456789abcdef";
    for (auto b : hash) {
        result += hex[b >> 4];
        result += hex[b & 15];
    }
    return result;
}
static Size identity(const wstring &id) {
    auto hash = digest(reinterpret_cast<const BYTE *>(id.data()), id.size() * sizeof(wchar_t));
    return std::stoull(hash.substr(0, 16), nullptr, 16);
}

// Resolve the physical ancestor, just like the passive discovery monitor.
// Windows may reuse a WPD path and object handles across a reconnect.
// Bind reviewed operations to this particular physical arrival.
struct Connection {
    wstring path;
    Size arrival{};
    bool operator==(const Connection &) const = default;
};
static Size arrival(PCWSTR path) {
    wchar_t id[MAX_DEVICE_ID_LEN]{};
    ULONG bytes = sizeof id;
    DEVPROPTYPE type{};
    DEVINST node{};
    if (CM_Get_Device_Interface_PropertyW(path, &DEVPKEY_Device_InstanceId, &type,
                                          reinterpret_cast<BYTE *>(id), &bytes, 0) != CR_SUCCESS ||
        type != DEVPROP_TYPE_STRING || CM_Locate_DevNodeW(&node, id, 0) != CR_SUCCESS)
        return 0;
    constexpr wchar_t prefix[] = L"USB\\VID_1949&PID_9981\\";
    while (CM_Get_Device_IDW(node, id, MAX_DEVICE_ID_LEN, 0) == CR_SUCCESS) {
        if (!_wcsnicmp(id, prefix, std::size(prefix) - 1) && id[std::size(prefix) - 1]) {
            Size stamp{};
            bytes = sizeof stamp;
            require(CM_Get_DevNode_PropertyW(node, &DEVPKEY_Device_LastArrivalDate, &type,
                                             reinterpret_cast<BYTE *>(&stamp), &bytes,
                                             0) == CR_SUCCESS &&
                        type == DEVPROP_TYPE_FILETIME && bytes == sizeof stamp && stamp,
                    Changed);
            return stamp;
        }
        DEVINST parent{};
        if (CM_Get_Parent(&parent, node, 0) != CR_SUCCESS)
            break;
        node = parent;
    }
    return 0;
}
static Connection reader() {
    GUID wpd = GUID_DEVINTERFACE_WPD;
    ULONG length{};
    require(CM_Get_Device_Interface_List_SizeW(&length, &wpd, nullptr, 0) == CR_SUCCESS, Busy);
    std::vector<wchar_t> paths(length);
    require(CM_Get_Device_Interface_ListW(&wpd, nullptr, paths.data(), length, 0) == CR_SUCCESS,
            Busy);
    Connection selected;
    for (auto p = paths.data(); *p; p += wcslen(p) + 1) {
        auto stamp = arrival(p);
        if (!stamp)
            continue;
        require(selected.path.empty(), Multiple);
        selected = {p, stamp};
    }
    require(!selected.path.empty(), Absent);
    return selected;
}

struct Entry {
    wstring id, name;
    bool folder;
    Size size;
    // A lookup hint, never sufficient authorization to delete.
    ULONG handle() const { return ULONG(identity(id)); }
};
static void arm(unsigned seconds = 90);
struct Kindle {
    ComPtr<IPortableDevice> device = create<IPortableDevice>(CLSID_PortableDeviceFTM);
    ComPtr<IPortableDeviceContent> content;
    ComPtr<IPortableDeviceProperties> props;
    ComPtr<IPortableDeviceResources> resources;
    Connection connection;
    wstring storage, docs;
    string token;
    Size free_space{};

    Values properties(const wstring &id) {
        Values values;
        check(props->GetValues(id.c_str(), nullptr, &values), List);
        return values;
    }
    std::vector<wstring> children(const wstring &parent) {
        ComPtr<IEnumPortableDeviceObjectIDs> items;
        check(content->EnumObjects(0, parent.c_str(), nullptr, &items), List);
        std::vector<wstring> ids;
        for (;;) {
            PWSTR id{};
            ULONG count{};
            HRESULT hr = items->Next(1, &id, &count);
            if (hr == S_FALSE && !count)
                break;
            require(hr == S_OK && count == 1 && ids.size() < 20000, List);
            ids.push_back(take(id));
        }
        return ids;
    }
    Entry entry(const wstring &id) {
        auto values = properties(id);
        GUID type{};
        check(values->GetGuidValue(WPD_OBJECT_CONTENT_TYPE, &type), List);
        bool folder = type == WPD_CONTENT_TYPE_FOLDER;
        PWSTR name{};
        if (FAILED(values->GetStringValue(WPD_OBJECT_ORIGINAL_FILE_NAME, &name)))
            check(values->GetStringValue(WPD_OBJECT_NAME, &name), List);
        Entry item{id, take(name), folder, 0};
        if (!folder)
            check(values->GetUnsignedLargeIntegerValue(WPD_OBJECT_SIZE, &item.size), List);
        return item;
    }
    std::optional<Entry> find(const wstring &parent, const wstring &name) {
        std::optional<Entry> found;
        for (auto &id : children(parent)) {
            auto item = entry(id);
            if (matches(item.name, name)) {
                require(!found, Conflict);
                found = item;
            }
        }
        return found;
    }
    wstring folder(const wstring &parent, const wstring &name) {
        auto item = find(parent, name);
        require(item && item->folder, List);
        return item->id;
    }
    explicit Kindle(bool write) : connection(reader()) {
        auto client = create<IPortableDeviceValues>(CLSID_PortableDeviceValues);
        check(client->SetStringValue(WPD_CLIENT_NAME, L"Hanni"));
        check(client->SetUnsignedIntegerValue(WPD_CLIENT_DESIRED_ACCESS,
                                              write ? GENERIC_READ | GENERIC_WRITE : GENERIC_READ));
        check(device->Open(connection.path.c_str(), client.Get()), Busy);
        check(device->Content(&content), Busy);
        check(content->Properties(&props), Busy);
        check(content->Transfer(&resources), Busy);
        Size capacity{};
        for (auto &id : children(WPD_DEVICE_OBJECT_ID)) {
            auto values = properties(id);
            GUID category{};
            if (FAILED(values->GetGuidValue(WPD_FUNCTIONAL_OBJECT_CATEGORY, &category)) ||
                category != WPD_FUNCTIONAL_CATEGORY_STORAGE)
                continue;
            require(storage.empty(), Storage);
            storage = id;
            check(values->GetUnsignedLargeIntegerValue(WPD_STORAGE_CAPACITY, &capacity), Storage);
            check(
                values->GetUnsignedLargeIntegerValue(WPD_STORAGE_FREE_SPACE_IN_BYTES, &free_space),
                Storage);
        }
        require(capacity && free_space <= capacity, Storage);
        docs = folder(storage, L"documents");
        token =
            std::to_string(identity(connection.path + L"|" + std::to_wstring(connection.arrival))) +
            ":" + std::to_string(identity(storage)) + ":" + std::to_string(identity(docs)) + ":" +
            std::to_string(capacity);
        std::cout << token << ' ' << free_space << std::endl;
    }
    string readback(const Entry &e) {
        arm();
        require(!e.folder && e.size && e.size <= 64 * MiB);
        ComPtr<IStream> stream;
        DWORD optimal{};
        check(
            resources->GetStream(e.id.c_str(), WPD_RESOURCE_DEFAULT, STGM_READ, &optimal, &stream));
        Bytes data(size_t(e.size));
        size_t offset = 0;
        while (offset < data.size()) {
            ULONG got{};
            auto chunk = ULONG(std::min<size_t>(65536, data.size() - offset));
            check(stream->Read(data.data() + offset, chunk, &got));
            require(got && got <= chunk);
            offset += got;
        }
        BYTE extra{};
        ULONG got{};
        check(stream->Read(&extra, 1, &got));
        require(!got);
        return digest(data.data(), data.size());
    }
    void inventory(bool verify) {
        for (auto &id : children(docs)) {
            auto e = entry(id);
            if (e.folder || !document(e.name))
                continue;
            auto hash = verify && e.size && e.size <= 64 * MiB ? readback(e) : "-";
            std::cout << e.handle() << '\t' << e.size << '\t' << hash << '\t' << utf8(e.name)
                      << '\n';
        }
    }
    void remove(const wstring &name, const string &handle, const string &hash) {
        require(document(name), Invalid);
        auto e = find(docs, name);
        require(e && !e->folder && e->name == name && std::to_string(e->handle()) == handle &&
                    readback(*e) == hash,
                Changed);
        auto current = find(docs, name);
        require(current && !current->folder && current->id == e->id && current->name == name &&
                    current->size == e->size && reader() == connection,
                Changed);
        auto ids =
            create<IPortableDevicePropVariantCollection>(CLSID_PortableDevicePropVariantCollection);
        PROPVARIANT v{};
        v.vt = VT_LPWSTR;
        v.pwszVal = e->id.data();
        check(ids->Add(&v));
        require(content->Delete(PORTABLE_DEVICE_DELETE_NO_RECURSION, ids.Get(), nullptr) == S_OK);
        require(!find(docs, name));
        std::cout << hash << std::endl;
    }
    Result put(const wstring &parent, const wstring &name, const Bytes &data, const string &hash) {
        auto old = find(parent, name);
        if (old) {
            require(!old->folder && old->size == data.size() && readback(*old) == hash, Conflict);
            return Same;
        }
        require(free_space >= data.size() + MiB, Full);
        auto values = create<IPortableDeviceValues>(CLSID_PortableDeviceValues);
        check(values->SetStringValue(WPD_OBJECT_PARENT_ID, parent.c_str()));
        check(values->SetStringValue(WPD_OBJECT_NAME, name.c_str()));
        check(values->SetStringValue(WPD_OBJECT_ORIGINAL_FILE_NAME, name.c_str()));
        check(values->SetUnsignedLargeIntegerValue(WPD_OBJECT_SIZE, data.size()));
        check(values->SetGuidValue(WPD_OBJECT_CONTENT_TYPE, WPD_CONTENT_TYPE_GENERIC_FILE));
        check(values->SetGuidValue(WPD_OBJECT_FORMAT, WPD_OBJECT_FORMAT_UNSPECIFIED));
        require(reader() == connection, Changed);
        ComPtr<IStream> stream;
        DWORD optimal{};
        check(content->CreateObjectWithPropertiesAndData(values.Get(), &stream, &optimal, nullptr));
        for (size_t pos = 0; pos < data.size();) {
            ULONG n = ULONG(std::min<size_t>(65536, data.size() - pos)), sent{};
            check(stream->Write(data.data() + pos, n, &sent));
            require(sent == n);
            pos += sent;
        }
        check(stream->Commit(STGC_DEFAULT));
        ComPtr<IPortableDeviceDataStream> written;
        check(stream.As(&written));
        PWSTR raw{};
        check(written->GetObjectID(&raw));
        auto id = take(raw);
        written.Reset();
        stream.Reset();
        auto copy = find(parent, name);
        require(copy && copy->id == id && copy->name == name && copy->size == data.size() &&
                readback(*copy) == hash);
        free_space -= data.size();
        return Ok;
    }
};
static string line() {
    char buf[256]{};
    require(bool(std::cin.getline(buf, sizeof buf)) && size_t(std::cin.gcount()) == strlen(buf) + 1,
            Invalid);
    return buf;
}
// Bound stalled COM calls without imposing a short timeout on filename review.
static std::atomic<Size> deadline;
static void arm(unsigned seconds) { deadline = GetTickCount64() + seconds * 1000ULL; }
static DWORD WINAPI watchdog(void *) {
    for (;;) {
        Sleep(1000);
        if (GetTickCount64() > deadline.load())
            TerminateProcess(GetCurrentProcess(), Uncertain);
    }
}
static Result session(Kindle &k) {
    auto name = wide(line());
    auto hash = line();
    require(document(name), Invalid);
    bool azw = name.ends_with(L".azw3");
    require(azw || name.ends_with(L".txt"), Invalid);
    Bytes jpeg;
    string key;
    if (hash.starts_with("cover ")) {
        key = hash.substr(6, 10);
        require(azw && key.size() == 10 &&
                    key.find_first_not_of("0123456789ABCDEF") == string::npos && hash.size() > 17 &&
                    hash[16] == ' ' && hash.find_first_not_of("0123456789", 17) == string::npos,
                Invalid);
        auto count = std::stoul(hash.substr(17));
        require(count >= 4 && count <= MiB, Invalid);
        hash = line();
        jpeg.resize(count);
        require(bool(std::cin.read(reinterpret_cast<char *>(jpeg.data()), count)) &&
                    jpeg[0] == 255 && jpeg[1] == 216 && jpeg[count - 2] == 255 &&
                    jpeg.back() == 217,
                Invalid);
    }
    Bytes data((azw ? 64 : 8) * MiB + 1);
    std::cin.read(reinterpret_cast<char *>(data.data()), data.size());
    require(std::cin.eof() && !std::cin.bad() && std::cin.gcount() > 0, Invalid);
    data.resize(size_t(std::cin.gcount()));
    require(digest(data.data(), data.size()) == hash, Invalid);
    if (azw)
        require(data.size() >= 78 && !memcmp(data.data() + 60, "BOOKMOBI", 8), Invalid);
    else
        require(!memchr(data.data(), 0, data.size()) &&
                    MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS,
                                        reinterpret_cast<char *>(data.data()), int(data.size()),
                                        nullptr, 0) > 0,
                Invalid);
    Result result = k.put(k.docs, name, data, hash);
    std::cout << hash << std::endl;
    if (!jpeg.empty()) {
        try {
            auto cache = k.folder(k.folder(k.storage, L"system"), L"thumbnails");
            auto thumb = digest(jpeg.data(), jpeg.size());
            k.put(cache, L"thumbnail_" + wide(key) + L"_EBOK_portrait.jpg", jpeg, thumb);
            std::cout << thumb << std::endl;
        } catch (Result) {
            // The missing second receipt reports a separate cover failure.
        }
    }
    return result;
}
static Result run(const string &cmd) {
    require(cmd == "probe" || cmd == "list" || cmd == "verify" || cmd == "remove" ||
                cmd == "session",
            Invalid);
    Kindle k(cmd == "remove" || cmd == "session");
    if (cmd == "list" || cmd == "verify")
        k.inventory(cmd == "verify");
    if (cmd == "remove" || cmd == "session") {
        arm(300);
        require(line() == k.token, Changed);
        arm();
        if (cmd == "session")
            return session(k);
        auto handle = line();
        auto hash = line();
        k.remove(wide(line()), handle, hash);
    }
    return Ok;
}
int main(int argc, char **argv) {
    if (argc != 2)
        return Invalid;
    _setmode(_fileno(stdin), _O_BINARY);
    _setmode(_fileno(stdout), _O_BINARY);
    arm();
    HANDLE timer = CreateThread(nullptr, 0, watchdog, nullptr, 0, nullptr);
    if (!timer)
        return Busy;
    CloseHandle(timer);
    if (FAILED(CoInitializeEx(nullptr, COINIT_MULTITHREADED)))
        return Busy;
    Result result = Uncertain;
    try {
        result = run(argv[1]);
    } catch (Result failure) {
        result = failure;
    } catch (...) {
        result = Uncertain;
    }
    CoUninitialize();
    return result;
}
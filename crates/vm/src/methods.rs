//! Built-in method dispatch for JavaScript objects and primitives.
//!
//! Provides method ID encoding, receiver tracking, and dispatch logic for
//! built-in methods on strings, arrays, objects, and other types. The
//! interpreter stores a method receiver when `GetProp` resolves to a
//! built-in method, then `Call` dispatches to the Rust implementation.

use rjs_core::{
    CLASS_ARRAY, CLASS_BOOLEAN, CLASS_DATE, CLASS_ERROR, CLASS_NUMBER, CLASS_REGEXP, CLASS_STRING,
    JsObject, JsString, JsTag, JsValue,
};

/// Marker base for bound method values. Methods are encoded as
/// `FunctionBytecode` pointers with value `BOUND_METHOD_MARKER + method_id`.
/// Must be far enough below `BUILTIN_FN_MARKER` (0x7FFF_FF00) to accommodate
/// all method IDs (currently up to ~832).
pub const BOUND_METHOD_MARKER: usize = 0x7FFF_F000;

/// Built-in method identifiers for dispatch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum MethodId {
    // Object methods
    ToString = 0,
    ValueOf = 1,
    HasOwnProperty = 2,
    // Array methods
    ArrayPush = 10,
    ArrayPop = 11,
    ArrayJoin = 12,
    ArrayIndexOf = 13,
    ArrayIncludes = 14,
    ArrayMap = 15,
    ArrayFilter = 16,
    ArrayForEach = 17,
    ArraySlice = 18,
    // String methods
    StringCharAt = 30,
    StringCharCodeAt = 31,
    StringIndexOf = 32,
    StringSlice = 33,
    StringToUpperCase = 34,
    StringToLowerCase = 35,
    StringTrim = 36,
    StringSplit = 37,
    StringReplace = 38,
    StringIncludes = 39,
    StringStartsWith = 40,
    StringEndsWith = 41,
    StringSubstring = 42,
    StringLastIndexOf = 43,
    StringRepeat = 44,
    StringPadStart = 45,
    StringPadEnd = 46,
    StringTrimStart = 47,
    StringTrimEnd = 48,
    StringAt = 49,
    StringConcat = 520,
    StringReplaceAll = 521,
    StringSearch = 522,
    StringMatch = 523,
    StringNormalize = 524,
    StringCodePointAt = 525,
    StringLocaleCompare = 526,
    StringMatchAll = 527,
    StringIsWellFormed = 528,
    StringToWellFormed = 529,
    ArrayToLocaleString = 530,
    ObjectToLocaleString = 531,
    // String static methods (additional)
    StringFromCodePoint = 101,
    StringRaw = 102,
    // Static methods on Object
    ObjectKeys = 50,
    ObjectValues = 51,
    ObjectCreate = 52,
    ObjectDefineProperty = 53,
    ObjectGetPrototypeOf = 54,
    ObjectAssign = 55,
    // Additional Array instance methods
    ArrayShift = 19,
    ArrayUnshift = 20,
    ArraySplice = 21,
    ArraySort = 22,
    ArrayReverse = 23,
    ArrayConcat = 24,
    ArrayEvery = 25,
    ArraySome = 26,
    ArrayReduce = 27,
    ArrayReduceRight = 28,
    ArrayFill = 29,
    ArrayCopyWithin = 500,
    ArrayLastIndexOf = 501,
    ArrayFind = 502,
    ArrayFindIndex = 503,
    ArrayFindLast = 504,
    ArrayFindLastIndex = 505,
    ArrayToSorted = 506,
    ArrayToReversed = 507,
    ArrayToSpliced = 508,
    ArrayWith = 509,
    ArrayFlat = 510,
    ArrayFlatMap = 511,
    ArrayAt = 512,
    ArrayToString = 513,
    ArrayKeys = 514,
    ArrayValues = 515,
    ArrayEntries = 516,
    // Static methods on Array
    ArrayIsArray = 60,
    ArrayFrom = 61,
    ArrayOf = 62,
    /// `Array.fromAsync(asyncIterable)` (ES2024).
    ArrayFromAsync = 63,
    // Math static methods
    MathAbs = 70,
    MathFloor = 71,
    MathCeil = 72,
    MathRound = 73,
    MathMax = 74,
    MathMin = 75,
    MathPow = 76,
    MathSqrt = 77,
    MathLog = 78,
    MathRandom = 79,
    MathTrunc = 80,
    MathSign = 81,
    MathCbrt = 82,
    MathLog2 = 83,
    MathLog10 = 84,
    MathLog1p = 85,
    MathExp = 86,
    MathExpm1 = 87,
    MathSin = 88,
    MathCos = 89,
    MathTan = 400,
    MathAsin = 401,
    MathAcos = 402,
    MathAtan = 403,
    MathAtan2 = 404,
    MathSinh = 405,
    MathCosh = 406,
    MathTanh = 407,
    MathAsinh = 408,
    MathAcosh = 409,
    MathAtanh = 410,
    MathHypot = 411,
    MathClz32 = 412,
    MathImul = 413,
    MathFround = 414,
    // Number static methods
    NumberIsNaN = 90,
    NumberIsFinite = 91,
    NumberIsInteger = 92,
    NumberIsSafeInteger = 93,
    NumberParseInt = 94,
    NumberParseFloat = 95,
    // Number prototype methods
    NumberToFixed = 96,
    NumberToStringRadix = 97,
    NumberToPrecision = 98,
    NumberToExponential = 99,
    // String static methods
    StringFromCharCode = 100,
    // Promise static methods
    PromiseResolve = 110,
    PromiseReject = 111,
    PromiseAll = 112,
    PromiseRace = 113,
    PromiseAllSettled = 114,
    PromiseAny = 115,
    PromiseTry = 116,
    PromiseWithResolvers = 117,
    // Promise instance methods
    PromiseThen = 120,
    PromiseCatch = 121,
    PromiseFinally = 122,
    // Iterator
    IteratorNext = 130,
    /// Generator.prototype.next
    GeneratorNext = 131,
    /// Generator.prototype.return
    GeneratorReturn = 132,
    /// Generator.prototype.throw
    GeneratorThrow = 133,
    // Iterator.prototype helper methods (ES2025)
    /// Iterator.prototype.map(fn)
    IteratorMap = 870,
    /// Iterator.prototype.filter(fn)
    IteratorFilter = 871,
    /// Iterator.prototype.take(n)
    IteratorTake = 872,
    /// Iterator.prototype.drop(n)
    IteratorDrop = 873,
    /// Iterator.prototype.flatMap(fn)
    IteratorFlatMap = 874,
    /// Iterator.prototype.reduce(fn, init)
    IteratorReduce = 875,
    /// Iterator.prototype.toArray()
    IteratorToArray = 876,
    /// Iterator.prototype.forEach(fn)
    IteratorForEach = 877,
    /// Iterator.prototype.some(fn)
    IteratorSome = 878,
    /// Iterator.prototype.every(fn)
    IteratorEvery = 879,
    /// Iterator.prototype.find(fn)
    IteratorFind = 880,
    /// Iterator.from(obj)
    IteratorFrom = 881,
    /// `%IteratorHelperPrototype%.return()` — forwards to the underlying
    /// iterator's `return` method once, marks the helper done, and
    /// returns `{value: undefined, done: true}`.
    IteratorHelperReturn = 884,
    /// Object.groupBy(iterable, fn)
    ObjectGroupBy = 882,
    /// Map.groupBy(iterable, fn)
    MapGroupBy = 883,
    // Map instance methods
    MapGet = 140,
    MapSet = 141,
    MapHas = 142,
    MapDelete = 143,
    MapClear = 144,
    MapKeys = 145,
    MapValues = 146,
    MapEntries = 147,
    MapForEach = 148,
    // Set instance methods
    SetAdd = 160,
    SetHas = 161,
    SetDelete = 162,
    SetClear = 163,
    SetValues = 164,
    SetEntries = 165,
    SetForEach = 166,
    // TypedArray instance methods
    TypedArraySet = 180,
    TypedArraySubarray = 181,
    TypedArraySlice = 182,
    TypedArrayFill = 183,
    TypedArrayCopyWithin = 184,
    TypedArrayIndexOf = 185,
    TypedArrayLastIndexOf = 186,
    TypedArrayIncludes = 187,
    TypedArrayJoin = 188,
    TypedArrayReverse = 189,
    TypedArrayForEach = 190,
    TypedArrayKeys = 191,
    TypedArrayValues = 192,
    TypedArrayEntries = 193,
    TypedArrayMap = 194,
    TypedArrayFilter = 195,
    TypedArrayReduce = 196,
    TypedArrayReduceRight = 197,
    TypedArrayEvery = 198,
    TypedArraySome = 199,
    TypedArrayFind = 200,
    TypedArrayFindIndex = 201,
    TypedArrayFindLast = 202,
    TypedArrayFindLastIndex = 203,
    TypedArraySort = 204,
    TypedArrayToSorted = 205,
    TypedArrayToReversed = 206,
    TypedArrayWith = 207,
    TypedArrayAt = 208,
    TypedArrayToString = 209,
    TypedArrayToLocaleString = 210,
    // TypedArray static methods
    TypedArrayFrom = 220,
    TypedArrayOf = 221,
    // WeakMap instance methods
    WeakMapGet = 230,
    WeakMapSet = 231,
    WeakMapHas = 232,
    WeakMapDelete = 233,
    // WeakSet instance methods
    WeakSetAdd = 234,
    WeakSetHas = 235,
    WeakSetDelete = 236,
    // WeakRef instance method
    WeakRefDeref = 237,
    // FinalizationRegistry instance methods
    FinRegRegister = 238,
    FinRegUnregister = 239,
    // Date static methods
    DateNow = 300,
    DateParse = 301,
    DateUTC = 302,
    // Date instance methods — getters (local)
    DateGetFullYear = 310,
    DateGetMonth = 311,
    DateGetDate = 312,
    DateGetDay = 313,
    DateGetHours = 314,
    DateGetMinutes = 315,
    DateGetSeconds = 316,
    DateGetMilliseconds = 317,
    // Date instance methods — getters (UTC)
    DateGetUTCFullYear = 320,
    DateGetUTCMonth = 321,
    DateGetUTCDate = 322,
    DateGetUTCDay = 323,
    DateGetUTCHours = 324,
    DateGetUTCMinutes = 325,
    DateGetUTCSeconds = 326,
    DateGetUTCMilliseconds = 327,
    // Date instance methods — setters (local)
    DateSetFullYear = 330,
    DateSetMonth = 331,
    DateSetDate = 332,
    DateSetHours = 333,
    DateSetMinutes = 334,
    DateSetSeconds = 335,
    DateSetMilliseconds = 336,
    // Date instance methods — setters (UTC)
    DateSetUTCFullYear = 340,
    DateSetUTCMonth = 341,
    DateSetUTCDate = 342,
    DateSetUTCHours = 343,
    DateSetUTCMinutes = 344,
    DateSetUTCSeconds = 345,
    DateSetUTCMilliseconds = 346,
    // Date instance methods — other
    DateGetTime = 350,
    DateSetTime = 351,
    DateGetTimezoneOffset = 352,
    DateValueOf = 353,
    // Date instance methods — string conversion
    DateToString = 360,
    DateToDateString = 361,
    DateToTimeString = 362,
    DateToISOString = 363,
    DateToUTCString = 364,
    DateToJSON = 365,
    DateToLocaleDateString = 366,
    DateToLocaleString = 367,
    DateToLocaleTimeString = 368,
    // Date [Symbol.toPrimitive]
    DateToPrimitive = 369,
    // Function.prototype methods
    FunctionCall = 600,
    FunctionApply = 601,
    FunctionBind = 602,
    FunctionToString = 603,
    // Additional Object static methods
    ObjectEntries = 700,
    ObjectDefineProperties = 701,
    ObjectGetOwnPropertyDescriptor = 702,
    ObjectGetOwnPropertyDescriptors = 703,
    ObjectGetOwnPropertyNames = 704,
    ObjectSetPrototypeOf = 705,
    ObjectIs = 706,
    ObjectHasOwn = 707,
    ObjectFreeze = 708,
    ObjectSeal = 709,
    ObjectIsFrozen = 710,
    ObjectIsSealed = 711,
    ObjectPreventExtensions = 712,
    ObjectIsExtensible = 713,
    ObjectFromEntries = 714,
    // Object instance methods
    PropertyIsEnumerable = 715,
    IsPrototypeOf = 716,
    // JSON static methods
    JsonParse = 750,
    JsonStringify = 751,
    // Symbol static methods
    SymbolFor = 760,
    SymbolKeyFor = 761,
    // String.prototype.substr (Annex B legacy)
    StringSubstr = 762,
    // Object.getOwnPropertySymbols
    ObjectGetOwnPropertySymbols = 763,
    // encodeURIComponent / decodeURIComponent / encodeURI / decodeURI
    EncodeURIComponent = 770,
    DecodeURIComponent = 771,
    EncodeURI = 772,
    DecodeURI = 773,
    // BigInt static methods
    BigIntAsUintN = 780,
    BigIntAsIntN = 781,
    // ArrayBuffer static methods
    ArrayBufferIsView = 790,
    ArrayBufferSlice = 791,
    ArrayBufferByteLength = 792,
    /// `ArrayBuffer.prototype.resize(newLength)` — resize a resizable buffer.
    ArrayBufferResize = 793,
    /// `ArrayBuffer.prototype.transfer(newLength)` — transfer contents and detach original.
    ArrayBufferTransfer = 794,
    /// `ArrayBuffer.prototype.transferToFixedLength(newLength)` — transfer to fixed-length.
    ArrayBufferTransferToFixedLength = 795,
    /// `get ArrayBuffer.prototype.resizable` — whether buffer is resizable.
    ArrayBufferResizable = 796,
    /// `get ArrayBuffer.prototype.maxByteLength` — maximum byte length.
    ArrayBufferMaxByteLength = 797,
    /// `get ArrayBuffer.prototype.detached` — whether buffer is detached.
    ArrayBufferDetached = 798,
    // RegExp instance methods
    RegExpTest = 800,
    RegExpExec = 801,
    RegExpToString = 802,
    /// `RegExp.prototype[Symbol.match]`
    RegExpSymbolMatch = 803,
    /// `RegExp.prototype[Symbol.replace]`
    RegExpSymbolReplace = 804,
    /// `RegExp.prototype[Symbol.search]`
    RegExpSymbolSearch = 805,
    /// `RegExp.prototype[Symbol.split]`
    RegExpSymbolSplit = 806,
    /// `RegExp.prototype[Symbol.matchAll]`
    RegExpSymbolMatchAll = 807,
    // Reflect static methods
    ReflectApply = 810,
    ReflectConstruct = 811,
    ReflectDefineProperty = 812,
    ReflectDeleteProperty = 813,
    ReflectGet = 814,
    ReflectGetOwnPropertyDescriptor = 815,
    ReflectGetPrototypeOf = 816,
    ReflectHas = 817,
    ReflectIsExtensible = 818,
    ReflectOwnKeys = 819,
    ReflectPreventExtensions = 820,
    ReflectSet = 821,
    ReflectSetPrototypeOf = 822,
    // Type-specific toString methods (distinct from Object.prototype.toString)
    BooleanToString = 830,
    StringWrapperToString = 831,
    ErrorToString = 832,
    // Map/WeakMap getOrInsert (ES2025)
    MapGetOrInsert = 860,
    MapGetOrInsertComputed = 861,
    WeakMapGetOrInsert = 862,
    WeakMapGetOrInsertComputed = 863,
    // Set prototype methods (ES2025)
    SetUnion = 833,
    SetIntersection = 834,
    SetDifference = 835,
    SetSymmetricDifference = 836,
    SetIsSubsetOf = 837,
    SetIsSupersetOf = 838,
    SetIsDisjointFrom = 839,
    // DataView instance methods — getters
    DataViewGetInt8 = 840,
    DataViewGetUint8 = 841,
    DataViewGetInt16 = 842,
    DataViewGetUint16 = 843,
    DataViewGetInt32 = 844,
    DataViewGetUint32 = 845,
    DataViewGetFloat32 = 846,
    DataViewGetFloat64 = 847,
    DataViewGetBigInt64 = 848,
    DataViewGetBigUint64 = 849,
    // DataView instance methods — setters
    DataViewSetInt8 = 850,
    DataViewSetUint8 = 851,
    DataViewSetInt16 = 852,
    DataViewSetUint16 = 853,
    DataViewSetInt32 = 854,
    DataViewSetUint32 = 855,
    DataViewSetFloat32 = 856,
    DataViewSetFloat64 = 857,
    DataViewSetBigInt64 = 858,
    DataViewSetBigUint64 = 859,
    // RegExp static methods
    /// `RegExp.escape(string)` — escapes special regexp characters.
    RegExpEscape = 900,
    // JSON static methods (ES2025 source-text proposal)
    /// `JSON.rawJSON(text)` — wrap a pre-stringified JSON snippet.
    JsonRawJSON = 901,
    /// `JSON.isRawJSON(value)` — check whether a value is a rawJSON wrapper.
    JsonIsRawJSON = 902,
    /// `Iterator.prototype[Symbol.iterator]` — identity helper that returns `this`.
    IteratorIdentity = 903,
    /// `Proxy.revocable(target, handler)` — returns `{ proxy, revoke }`.
    ProxyRevocable = 904,
    /// `get [Symbol.species]()` — returns `this`. Used as the getter on
    /// `Promise[Symbol.species]`, `Array[Symbol.species]`, etc.
    SpeciesGetter = 905,
    /// `Function.prototype[Symbol.hasInstance]` — performs `OrdinaryHasInstance`
    /// with `this` as the constructor and the first argument as the value.
    FunctionHasInstance = 906,
    /// Annex B §B.2.2 `Object.prototype.__defineGetter__(key, getter)`.
    ObjectDefineGetter = 907,
    /// Annex B §B.2.2 `Object.prototype.__defineSetter__(key, setter)`.
    ObjectDefineSetter = 908,
    /// Annex B §B.2.2 `Object.prototype.__lookupGetter__(key)`.
    ObjectLookupGetter = 909,
    /// Annex B §B.2.2 `Object.prototype.__lookupSetter__(key)`.
    ObjectLookupSetter = 910,
    /// `get RegExp.prototype.flags` — §22.2.6.3.
    RegExpFlagsGetter = 911,
    /// `get RegExp.prototype.source` — §22.2.6.10.
    RegExpSourceGetter = 912,
    /// `get RegExp.prototype.global` — §22.2.6.4.
    RegExpGlobalGetter = 913,
    /// `get RegExp.prototype.ignoreCase` — §22.2.6.6.
    RegExpIgnoreCaseGetter = 914,
    /// `get RegExp.prototype.multiline` — §22.2.6.9.
    RegExpMultilineGetter = 915,
    /// `get RegExp.prototype.dotAll` — §22.2.6.2.
    RegExpDotAllGetter = 916,
    /// `get RegExp.prototype.sticky` — §22.2.6.13.
    RegExpStickyGetter = 917,
    /// `get RegExp.prototype.unicode` — §22.2.6.17.
    RegExpUnicodeGetter = 918,
    /// `get RegExp.prototype.hasIndices` — §22.2.6.5.
    RegExpHasIndicesGetter = 919,
    /// `get RegExp.prototype.unicodeSets` — §22.2.6.18.
    RegExpUnicodeSetsGetter = 920,
    /// `get Map.prototype.size` — §24.1.3.10.
    MapSizeGetter = 921,
    /// `get Set.prototype.size` — §24.2.3.9.
    SetSizeGetter = 922,
    /// `Symbol.prototype[@@toPrimitive](hint)` — §20.4.3.5.
    SymbolToPrimitive = 923,
    /// Annex B §B.2.2.1 `get Object.prototype.__proto__` — returns
    /// `OrdinaryObjectPrototype` of the receiver after `ToObject`.
    ObjectProtoGet = 924,
    /// Annex B §B.2.2.1 `set Object.prototype.__proto__` — installs a new
    /// `[[Prototype]]` on the receiver, honoring the ordinary cycle check.
    ObjectProtoSet = 925,
    /// `Number.prototype.valueOf()` per §21.1.3.7 — throws `TypeError` if
    /// `this` is not a Number (primitive or wrapper object).
    NumberValueOf = 926,
    /// `Boolean.prototype.valueOf()` per §20.3.3.3 — throws `TypeError` if
    /// `this` is not a Boolean (primitive or wrapper object).
    BooleanValueOf = 927,
    /// `String.prototype.valueOf()` per §22.1.3.34 — throws `TypeError` if
    /// `this` is not a String (primitive or wrapper object).
    StringValueOf = 928,
    /// `get Symbol.prototype.description` per §20.4.3.2 — returns the
    /// Symbol's description (string or undefined).
    SymbolDescriptionGetter = 929,
    /// `BigInt.prototype.toString(radix)` per §21.2.3.3 — returns the
    /// BigInt's decimal (or radix-specific) representation.
    BigIntToString = 930,
    /// `BigInt.prototype.valueOf()` per §21.2.3.4 — returns the primitive
    /// BigInt; throws `TypeError` on non-BigInt receivers.
    BigIntValueOf = 931,
    /// `get %TypedArray%.prototype[@@toStringTag]` per §23.2.3.32 —
    /// returns the typed-array kind name ("Int8Array", "Uint8Array", ...)
    /// or `undefined` when the receiver lacks a `[[TypedArrayName]]` slot.
    TypedArrayToStringTagGetter = 932,
    /// `Symbol.prototype.toString()` per §20.4.3.3 — returns
    /// `"Symbol(<description>)"` for Symbol primitives and wrappers.
    SymbolToString = 933,
    /// `Symbol.prototype.valueOf()` per §20.4.3.4 — returns the primitive
    /// Symbol; throws `TypeError` on non-Symbol receivers.
    SymbolValueOf = 934,
}

/// Return the JavaScript name and expected argument count for a built-in
/// method.  Used to synthesise `.name` and `.length` on method values.
pub fn method_info(id: MethodId) -> (&'static str, u16) {
    match id {
        // Object methods
        MethodId::ToString => ("toString", 0),
        MethodId::ValueOf => ("valueOf", 0),
        MethodId::HasOwnProperty => ("hasOwnProperty", 1),
        // Array instance methods
        MethodId::ArrayPush => ("push", 1),
        MethodId::ArrayPop => ("pop", 0),
        MethodId::ArrayJoin => ("join", 1),
        MethodId::ArrayIndexOf => ("indexOf", 1),
        MethodId::ArrayIncludes => ("includes", 1),
        MethodId::ArrayMap => ("map", 1),
        MethodId::ArrayFilter => ("filter", 1),
        MethodId::ArrayForEach => ("forEach", 1),
        MethodId::ArraySlice => ("slice", 2),
        MethodId::ArrayShift => ("shift", 0),
        MethodId::ArrayUnshift => ("unshift", 1),
        MethodId::ArraySplice => ("splice", 2),
        MethodId::ArraySort => ("sort", 1),
        MethodId::ArrayReverse => ("reverse", 0),
        MethodId::ArrayConcat => ("concat", 1),
        MethodId::ArrayEvery => ("every", 1),
        MethodId::ArraySome => ("some", 1),
        MethodId::ArrayReduce => ("reduce", 1),
        MethodId::ArrayReduceRight => ("reduceRight", 1),
        MethodId::ArrayFill => ("fill", 1),
        MethodId::ArrayCopyWithin => ("copyWithin", 2),
        MethodId::ArrayLastIndexOf => ("lastIndexOf", 1),
        MethodId::ArrayFind => ("find", 1),
        MethodId::ArrayFindIndex => ("findIndex", 1),
        MethodId::ArrayFindLast => ("findLast", 1),
        MethodId::ArrayFindLastIndex => ("findLastIndex", 1),
        MethodId::ArrayToSorted => ("toSorted", 1),
        MethodId::ArrayToReversed => ("toReversed", 0),
        MethodId::ArrayToSpliced => ("toSpliced", 2),
        MethodId::ArrayWith => ("with", 2),
        MethodId::ArrayFlat => ("flat", 0),
        MethodId::ArrayFlatMap => ("flatMap", 1),
        MethodId::ArrayAt => ("at", 1),
        MethodId::ArrayToString => ("toString", 0),
        MethodId::ArrayKeys => ("keys", 0),
        MethodId::ArrayValues => ("values", 0),
        MethodId::ArrayEntries => ("entries", 0),
        // Array static methods
        MethodId::ArrayIsArray => ("isArray", 1),
        MethodId::ArrayFrom => ("from", 1),
        MethodId::ArrayOf => ("of", 0),
        MethodId::ArrayFromAsync => ("fromAsync", 1),
        // String instance methods
        MethodId::StringCharAt => ("charAt", 1),
        MethodId::StringCharCodeAt => ("charCodeAt", 1),
        MethodId::StringIndexOf => ("indexOf", 1),
        MethodId::StringSlice => ("slice", 2),
        MethodId::StringToUpperCase => ("toUpperCase", 0),
        MethodId::StringToLowerCase => ("toLowerCase", 0),
        MethodId::StringTrim => ("trim", 0),
        MethodId::StringSplit => ("split", 2),
        MethodId::StringReplace => ("replace", 2),
        MethodId::StringIncludes => ("includes", 1),
        MethodId::StringStartsWith => ("startsWith", 1),
        MethodId::StringEndsWith => ("endsWith", 1),
        MethodId::StringSubstring => ("substring", 2),
        MethodId::StringLastIndexOf => ("lastIndexOf", 1),
        MethodId::StringRepeat => ("repeat", 1),
        MethodId::StringPadStart => ("padStart", 1),
        MethodId::StringPadEnd => ("padEnd", 1),
        MethodId::StringTrimStart => ("trimStart", 0),
        MethodId::StringTrimEnd => ("trimEnd", 0),
        MethodId::StringAt => ("at", 1),
        MethodId::StringConcat => ("concat", 1),
        MethodId::StringReplaceAll => ("replaceAll", 2),
        MethodId::StringSearch => ("search", 1),
        MethodId::StringMatch => ("match", 1),
        MethodId::StringNormalize => ("normalize", 0),
        MethodId::StringCodePointAt => ("codePointAt", 1),
        MethodId::StringLocaleCompare => ("localeCompare", 1),
        MethodId::StringMatchAll => ("matchAll", 1),
        MethodId::StringIsWellFormed => ("isWellFormed", 0),
        MethodId::StringToWellFormed => ("toWellFormed", 0),
        MethodId::ArrayToLocaleString => ("toLocaleString", 0),
        MethodId::ObjectToLocaleString => ("toLocaleString", 0),
        // String static methods
        MethodId::StringFromCharCode => ("fromCharCode", 1),
        MethodId::StringFromCodePoint => ("fromCodePoint", 1),
        MethodId::StringRaw => ("raw", 1),
        MethodId::StringSubstr => ("substr", 2),
        // Math static methods
        MethodId::MathAbs => ("abs", 1),
        MethodId::MathFloor => ("floor", 1),
        MethodId::MathCeil => ("ceil", 1),
        MethodId::MathRound => ("round", 1),
        MethodId::MathMax => ("max", 2),
        MethodId::MathMin => ("min", 2),
        MethodId::MathPow => ("pow", 2),
        MethodId::MathSqrt => ("sqrt", 1),
        MethodId::MathLog => ("log", 1),
        MethodId::MathRandom => ("random", 0),
        MethodId::MathTrunc => ("trunc", 1),
        MethodId::MathSign => ("sign", 1),
        MethodId::MathCbrt => ("cbrt", 1),
        MethodId::MathLog2 => ("log2", 1),
        MethodId::MathLog10 => ("log10", 1),
        MethodId::MathLog1p => ("log1p", 1),
        MethodId::MathExp => ("exp", 1),
        MethodId::MathExpm1 => ("expm1", 1),
        MethodId::MathSin => ("sin", 1),
        MethodId::MathCos => ("cos", 1),
        MethodId::MathTan => ("tan", 1),
        MethodId::MathAsin => ("asin", 1),
        MethodId::MathAcos => ("acos", 1),
        MethodId::MathAtan => ("atan", 1),
        MethodId::MathAtan2 => ("atan2", 2),
        MethodId::MathSinh => ("sinh", 1),
        MethodId::MathCosh => ("cosh", 1),
        MethodId::MathTanh => ("tanh", 1),
        MethodId::MathAsinh => ("asinh", 1),
        MethodId::MathAcosh => ("acosh", 1),
        MethodId::MathAtanh => ("atanh", 1),
        MethodId::MathHypot => ("hypot", 2),
        MethodId::MathClz32 => ("clz32", 1),
        MethodId::MathImul => ("imul", 2),
        MethodId::MathFround => ("fround", 1),
        // Number static methods
        MethodId::NumberIsNaN => ("isNaN", 1),
        MethodId::NumberIsFinite => ("isFinite", 1),
        MethodId::NumberIsInteger => ("isInteger", 1),
        MethodId::NumberIsSafeInteger => ("isSafeInteger", 1),
        MethodId::NumberParseInt => ("parseInt", 2),
        MethodId::NumberParseFloat => ("parseFloat", 1),
        // Number prototype methods
        MethodId::NumberToFixed => ("toFixed", 1),
        MethodId::NumberToStringRadix => ("toString", 1),
        MethodId::NumberToPrecision => ("toPrecision", 1),
        MethodId::NumberToExponential => ("toExponential", 1),
        // Promise static methods
        MethodId::PromiseResolve => ("resolve", 1),
        MethodId::PromiseReject => ("reject", 1),
        MethodId::PromiseAll => ("all", 1),
        MethodId::PromiseRace => ("race", 1),
        MethodId::PromiseAllSettled => ("allSettled", 1),
        MethodId::PromiseAny => ("any", 1),
        MethodId::PromiseTry => ("try", 1),
        MethodId::PromiseWithResolvers => ("withResolvers", 0),
        // Promise instance methods
        MethodId::PromiseThen => ("then", 2),
        MethodId::PromiseCatch => ("catch", 1),
        MethodId::PromiseFinally => ("finally", 1),
        // Iterator / Generator
        MethodId::IteratorNext => ("next", 1),
        MethodId::GeneratorNext => ("next", 1),
        MethodId::GeneratorReturn => ("return", 1),
        MethodId::GeneratorThrow => ("throw", 1),
        // Iterator helpers (ES2025)
        MethodId::IteratorMap => ("map", 1),
        MethodId::IteratorFilter => ("filter", 1),
        MethodId::IteratorTake => ("take", 1),
        MethodId::IteratorDrop => ("drop", 1),
        MethodId::IteratorFlatMap => ("flatMap", 1),
        MethodId::IteratorReduce => ("reduce", 1),
        MethodId::IteratorToArray => ("toArray", 0),
        MethodId::IteratorForEach => ("forEach", 1),
        MethodId::IteratorSome => ("some", 1),
        MethodId::IteratorEvery => ("every", 1),
        MethodId::IteratorFind => ("find", 1),
        MethodId::IteratorFrom => ("from", 1),
        MethodId::IteratorHelperReturn => ("return", 0),
        MethodId::ObjectGroupBy => ("groupBy", 2),
        MethodId::MapGroupBy => ("groupBy", 2),
        // Map instance methods
        MethodId::MapGet => ("get", 1),
        MethodId::MapSet => ("set", 2),
        MethodId::MapHas => ("has", 1),
        MethodId::MapDelete => ("delete", 1),
        MethodId::MapClear => ("clear", 0),
        MethodId::MapKeys => ("keys", 0),
        MethodId::MapValues => ("values", 0),
        MethodId::MapEntries => ("entries", 0),
        MethodId::MapForEach => ("forEach", 1),
        // Set instance methods
        MethodId::SetAdd => ("add", 1),
        MethodId::SetHas => ("has", 1),
        MethodId::SetDelete => ("delete", 1),
        MethodId::SetClear => ("clear", 0),
        MethodId::SetValues => ("values", 0),
        MethodId::SetEntries => ("entries", 0),
        MethodId::SetForEach => ("forEach", 1),
        // TypedArray instance methods
        MethodId::TypedArraySet => ("set", 1),
        MethodId::TypedArraySubarray => ("subarray", 2),
        MethodId::TypedArraySlice => ("slice", 2),
        MethodId::TypedArrayFill => ("fill", 1),
        MethodId::TypedArrayCopyWithin => ("copyWithin", 2),
        MethodId::TypedArrayIndexOf => ("indexOf", 1),
        MethodId::TypedArrayLastIndexOf => ("lastIndexOf", 1),
        MethodId::TypedArrayIncludes => ("includes", 1),
        MethodId::TypedArrayJoin => ("join", 1),
        MethodId::TypedArrayReverse => ("reverse", 0),
        MethodId::TypedArrayForEach => ("forEach", 1),
        MethodId::TypedArrayKeys => ("keys", 0),
        MethodId::TypedArrayValues => ("values", 0),
        MethodId::TypedArrayEntries => ("entries", 0),
        MethodId::TypedArrayMap => ("map", 1),
        MethodId::TypedArrayFilter => ("filter", 1),
        MethodId::TypedArrayReduce => ("reduce", 1),
        MethodId::TypedArrayReduceRight => ("reduceRight", 1),
        MethodId::TypedArrayEvery => ("every", 1),
        MethodId::TypedArraySome => ("some", 1),
        MethodId::TypedArrayFind => ("find", 1),
        MethodId::TypedArrayFindIndex => ("findIndex", 1),
        MethodId::TypedArrayFindLast => ("findLast", 1),
        MethodId::TypedArrayFindLastIndex => ("findLastIndex", 1),
        MethodId::TypedArraySort => ("sort", 1),
        MethodId::TypedArrayToSorted => ("toSorted", 1),
        MethodId::TypedArrayToReversed => ("toReversed", 0),
        MethodId::TypedArrayWith => ("with", 2),
        MethodId::TypedArrayAt => ("at", 1),
        MethodId::TypedArrayToString => ("toString", 0),
        MethodId::TypedArrayToLocaleString => ("toLocaleString", 0),
        // TypedArray static methods
        MethodId::TypedArrayFrom => ("from", 1),
        MethodId::TypedArrayOf => ("of", 0),
        // WeakMap
        MethodId::WeakMapGet => ("get", 1),
        MethodId::WeakMapSet => ("set", 2),
        MethodId::WeakMapHas => ("has", 1),
        MethodId::WeakMapDelete => ("delete", 1),
        // WeakSet
        MethodId::WeakSetAdd => ("add", 1),
        MethodId::WeakSetHas => ("has", 1),
        MethodId::WeakSetDelete => ("delete", 1),
        // WeakRef
        MethodId::WeakRefDeref => ("deref", 0),
        // FinalizationRegistry
        MethodId::FinRegRegister => ("register", 2),
        MethodId::FinRegUnregister => ("unregister", 1),
        // Date static methods
        MethodId::DateNow => ("now", 0),
        MethodId::DateParse => ("parse", 1),
        MethodId::DateUTC => ("UTC", 7),
        // Date instance methods - getters (local)
        MethodId::DateGetFullYear => ("getFullYear", 0),
        MethodId::DateGetMonth => ("getMonth", 0),
        MethodId::DateGetDate => ("getDate", 0),
        MethodId::DateGetDay => ("getDay", 0),
        MethodId::DateGetHours => ("getHours", 0),
        MethodId::DateGetMinutes => ("getMinutes", 0),
        MethodId::DateGetSeconds => ("getSeconds", 0),
        MethodId::DateGetMilliseconds => ("getMilliseconds", 0),
        // Date instance methods - getters (UTC)
        MethodId::DateGetUTCFullYear => ("getUTCFullYear", 0),
        MethodId::DateGetUTCMonth => ("getUTCMonth", 0),
        MethodId::DateGetUTCDate => ("getUTCDate", 0),
        MethodId::DateGetUTCDay => ("getUTCDay", 0),
        MethodId::DateGetUTCHours => ("getUTCHours", 0),
        MethodId::DateGetUTCMinutes => ("getUTCMinutes", 0),
        MethodId::DateGetUTCSeconds => ("getUTCSeconds", 0),
        MethodId::DateGetUTCMilliseconds => ("getUTCMilliseconds", 0),
        // Date instance methods - setters (local)
        MethodId::DateSetFullYear => ("setFullYear", 3),
        MethodId::DateSetMonth => ("setMonth", 2),
        MethodId::DateSetDate => ("setDate", 1),
        MethodId::DateSetHours => ("setHours", 4),
        MethodId::DateSetMinutes => ("setMinutes", 3),
        MethodId::DateSetSeconds => ("setSeconds", 2),
        MethodId::DateSetMilliseconds => ("setMilliseconds", 1),
        // Date instance methods - setters (UTC)
        MethodId::DateSetUTCFullYear => ("setUTCFullYear", 3),
        MethodId::DateSetUTCMonth => ("setUTCMonth", 2),
        MethodId::DateSetUTCDate => ("setUTCDate", 1),
        MethodId::DateSetUTCHours => ("setUTCHours", 4),
        MethodId::DateSetUTCMinutes => ("setUTCMinutes", 3),
        MethodId::DateSetUTCSeconds => ("setUTCSeconds", 2),
        MethodId::DateSetUTCMilliseconds => ("setUTCMilliseconds", 1),
        // Date instance methods - other
        MethodId::DateGetTime => ("getTime", 0),
        MethodId::DateSetTime => ("setTime", 1),
        MethodId::DateGetTimezoneOffset => ("getTimezoneOffset", 0),
        MethodId::DateValueOf => ("valueOf", 0),
        // Date instance methods - string conversion
        MethodId::DateToString => ("toString", 0),
        MethodId::DateToDateString => ("toDateString", 0),
        MethodId::DateToTimeString => ("toTimeString", 0),
        MethodId::DateToISOString => ("toISOString", 0),
        MethodId::DateToUTCString => ("toUTCString", 0),
        MethodId::DateToJSON => ("toJSON", 1),
        MethodId::DateToLocaleDateString => ("toLocaleDateString", 0),
        MethodId::DateToLocaleString => ("toLocaleString", 0),
        MethodId::DateToLocaleTimeString => ("toLocaleTimeString", 0),
        MethodId::DateToPrimitive => ("[Symbol.toPrimitive]", 1),
        // Function.prototype methods
        MethodId::FunctionCall => ("call", 1),
        MethodId::FunctionApply => ("apply", 2),
        MethodId::FunctionBind => ("bind", 1),
        MethodId::FunctionToString => ("toString", 0),
        // Object static methods
        MethodId::ObjectKeys => ("keys", 1),
        MethodId::ObjectValues => ("values", 1),
        MethodId::ObjectCreate => ("create", 2),
        MethodId::ObjectDefineProperty => ("defineProperty", 3),
        MethodId::ObjectGetPrototypeOf => ("getPrototypeOf", 1),
        MethodId::ObjectAssign => ("assign", 2),
        MethodId::ObjectEntries => ("entries", 1),
        MethodId::ObjectDefineProperties => ("defineProperties", 2),
        MethodId::ObjectGetOwnPropertyDescriptor => ("getOwnPropertyDescriptor", 2),
        MethodId::ObjectGetOwnPropertyDescriptors => ("getOwnPropertyDescriptors", 1),
        MethodId::ObjectGetOwnPropertyNames => ("getOwnPropertyNames", 1),
        MethodId::ObjectSetPrototypeOf => ("setPrototypeOf", 2),
        MethodId::ObjectIs => ("is", 2),
        MethodId::ObjectHasOwn => ("hasOwn", 2),
        MethodId::ObjectFreeze => ("freeze", 1),
        MethodId::ObjectSeal => ("seal", 1),
        MethodId::ObjectIsFrozen => ("isFrozen", 1),
        MethodId::ObjectIsSealed => ("isSealed", 1),
        MethodId::ObjectPreventExtensions => ("preventExtensions", 1),
        MethodId::ObjectIsExtensible => ("isExtensible", 1),
        MethodId::ObjectFromEntries => ("fromEntries", 1),
        MethodId::PropertyIsEnumerable => ("propertyIsEnumerable", 1),
        MethodId::IsPrototypeOf => ("isPrototypeOf", 1),
        MethodId::ObjectGetOwnPropertySymbols => ("getOwnPropertySymbols", 1),
        // JSON
        MethodId::JsonParse => ("parse", 2),
        MethodId::JsonStringify => ("stringify", 3),
        // Symbol
        MethodId::SymbolFor => ("for", 1),
        MethodId::SymbolKeyFor => ("keyFor", 1),
        // URI
        MethodId::EncodeURIComponent => ("encodeURIComponent", 1),
        MethodId::DecodeURIComponent => ("decodeURIComponent", 1),
        MethodId::EncodeURI => ("encodeURI", 1),
        MethodId::DecodeURI => ("decodeURI", 1),
        // BigInt
        MethodId::BigIntAsUintN => ("asUintN", 2),
        MethodId::BigIntAsIntN => ("asIntN", 2),
        // ArrayBuffer
        MethodId::ArrayBufferIsView => ("isView", 1),
        MethodId::ArrayBufferSlice => ("slice", 2),
        MethodId::ArrayBufferByteLength => ("byteLength", 0),
        MethodId::ArrayBufferResize => ("resize", 1),
        MethodId::ArrayBufferTransfer => ("transfer", 0),
        MethodId::ArrayBufferTransferToFixedLength => ("transferToFixedLength", 0),
        MethodId::ArrayBufferResizable => ("resizable", 0),
        MethodId::ArrayBufferMaxByteLength => ("maxByteLength", 0),
        MethodId::ArrayBufferDetached => ("detached", 0),
        // RegExp
        MethodId::RegExpTest => ("test", 1),
        MethodId::RegExpExec => ("exec", 1),
        MethodId::RegExpToString => ("toString", 0),
        MethodId::RegExpSymbolMatch => ("[Symbol.match]", 1),
        MethodId::RegExpSymbolReplace => ("[Symbol.replace]", 2),
        MethodId::RegExpSymbolSearch => ("[Symbol.search]", 1),
        MethodId::RegExpSymbolSplit => ("[Symbol.split]", 2),
        MethodId::RegExpSymbolMatchAll => ("[Symbol.matchAll]", 1),
        // Reflect
        MethodId::ReflectApply => ("apply", 3),
        MethodId::ReflectConstruct => ("construct", 2),
        MethodId::ReflectDefineProperty => ("defineProperty", 3),
        MethodId::ReflectDeleteProperty => ("deleteProperty", 2),
        MethodId::ReflectGet => ("get", 2),
        MethodId::ReflectGetOwnPropertyDescriptor => ("getOwnPropertyDescriptor", 2),
        MethodId::ReflectGetPrototypeOf => ("getPrototypeOf", 1),
        MethodId::ReflectHas => ("has", 2),
        MethodId::ReflectIsExtensible => ("isExtensible", 1),
        MethodId::ReflectOwnKeys => ("ownKeys", 1),
        MethodId::ReflectPreventExtensions => ("preventExtensions", 1),
        MethodId::ReflectSet => ("set", 3),
        MethodId::ReflectSetPrototypeOf => ("setPrototypeOf", 2),
        MethodId::BooleanToString => ("toString", 0),
        MethodId::StringWrapperToString => ("toString", 0),
        MethodId::ErrorToString => ("toString", 0),
        // Map/WeakMap getOrInsert (ES2025)
        MethodId::MapGetOrInsert => ("getOrInsert", 2),
        MethodId::MapGetOrInsertComputed => ("getOrInsertComputed", 2),
        MethodId::WeakMapGetOrInsert => ("getOrInsert", 2),
        MethodId::WeakMapGetOrInsertComputed => ("getOrInsertComputed", 2),
        // Set methods (ES2025)
        MethodId::SetUnion => ("union", 1),
        MethodId::SetIntersection => ("intersection", 1),
        MethodId::SetDifference => ("difference", 1),
        MethodId::SetSymmetricDifference => ("symmetricDifference", 1),
        MethodId::SetIsSubsetOf => ("isSubsetOf", 1),
        MethodId::SetIsSupersetOf => ("isSupersetOf", 1),
        MethodId::SetIsDisjointFrom => ("isDisjointFrom", 1),
        // DataView getters
        MethodId::DataViewGetInt8 => ("getInt8", 1),
        MethodId::DataViewGetUint8 => ("getUint8", 1),
        MethodId::DataViewGetInt16 => ("getInt16", 1),
        MethodId::DataViewGetUint16 => ("getUint16", 1),
        MethodId::DataViewGetInt32 => ("getInt32", 1),
        MethodId::DataViewGetUint32 => ("getUint32", 1),
        MethodId::DataViewGetFloat32 => ("getFloat32", 1),
        MethodId::DataViewGetFloat64 => ("getFloat64", 1),
        MethodId::DataViewGetBigInt64 => ("getBigInt64", 1),
        MethodId::DataViewGetBigUint64 => ("getBigUint64", 1),
        // DataView setters
        MethodId::DataViewSetInt8 => ("setInt8", 2),
        MethodId::DataViewSetUint8 => ("setUint8", 2),
        MethodId::DataViewSetInt16 => ("setInt16", 2),
        MethodId::DataViewSetUint16 => ("setUint16", 2),
        MethodId::DataViewSetInt32 => ("setInt32", 2),
        MethodId::DataViewSetUint32 => ("setUint32", 2),
        MethodId::DataViewSetFloat32 => ("setFloat32", 2),
        MethodId::DataViewSetFloat64 => ("setFloat64", 2),
        MethodId::DataViewSetBigInt64 => ("setBigInt64", 2),
        MethodId::DataViewSetBigUint64 => ("setBigUint64", 2),
        // RegExp static methods
        MethodId::RegExpEscape => ("escape", 1),
        // JSON static (ES2025)
        MethodId::JsonRawJSON => ("rawJSON", 1),
        MethodId::JsonIsRawJSON => ("isRawJSON", 1),
        MethodId::IteratorIdentity => ("[Symbol.iterator]", 0),
        MethodId::ProxyRevocable => ("revocable", 2),
        MethodId::SpeciesGetter => ("get [Symbol.species]", 0),
        MethodId::FunctionHasInstance => ("[Symbol.hasInstance]", 1),
        MethodId::ObjectDefineGetter => ("__defineGetter__", 2),
        MethodId::ObjectDefineSetter => ("__defineSetter__", 2),
        MethodId::ObjectLookupGetter => ("__lookupGetter__", 1),
        MethodId::ObjectLookupSetter => ("__lookupSetter__", 1),
        MethodId::RegExpFlagsGetter => ("get flags", 0),
        MethodId::RegExpSourceGetter => ("get source", 0),
        MethodId::RegExpGlobalGetter => ("get global", 0),
        MethodId::RegExpIgnoreCaseGetter => ("get ignoreCase", 0),
        MethodId::RegExpMultilineGetter => ("get multiline", 0),
        MethodId::RegExpDotAllGetter => ("get dotAll", 0),
        MethodId::RegExpStickyGetter => ("get sticky", 0),
        MethodId::RegExpUnicodeGetter => ("get unicode", 0),
        MethodId::RegExpHasIndicesGetter => ("get hasIndices", 0),
        MethodId::RegExpUnicodeSetsGetter => ("get unicodeSets", 0),
        MethodId::MapSizeGetter => ("get size", 0),
        MethodId::SetSizeGetter => ("get size", 0),
        MethodId::SymbolToPrimitive => ("[Symbol.toPrimitive]", 1),
        MethodId::ObjectProtoGet => ("get __proto__", 0),
        MethodId::ObjectProtoSet => ("set __proto__", 1),
        MethodId::NumberValueOf => ("valueOf", 0),
        MethodId::BooleanValueOf => ("valueOf", 0),
        MethodId::StringValueOf => ("valueOf", 0),
        MethodId::SymbolDescriptionGetter => ("get description", 0),
        MethodId::SymbolToString => ("toString", 0),
        MethodId::SymbolValueOf => ("valueOf", 0),
        MethodId::BigIntToString => ("toString", 1),
        MethodId::BigIntValueOf => ("valueOf", 0),
        MethodId::TypedArrayToStringTagGetter => ("get [Symbol.toStringTag]", 0),
    }
}

/// Create a `JsValue` representing a bound built-in method.
pub fn make_method_value(method: MethodId) -> JsValue {
    let marker = BOUND_METHOD_MARKER + method as usize;
    #[allow(clippy::cast_possible_truncation)]
    JsValue::new_ptr(JsTag::FunctionBytecode, marker as *mut u8)
}

/// Check if a `JsValue` is a bound method, returning the method ID if so.
pub fn extract_method_id(val: JsValue) -> Option<MethodId> {
    if val.tag() != JsTag::FunctionBytecode as i32 {
        return None;
    }
    let idx = val.as_ptr().map_or(0, |p| p as usize);
    if !(BOUND_METHOD_MARKER..BOUND_METHOD_MARKER + 1024).contains(&idx) {
        return None;
    }
    let id = idx - BOUND_METHOD_MARKER;
    method_id_from_u16(id as u16)
}

/// Convert a u16 to a `MethodId`, returning `None` for unknown IDs.
pub fn method_id_from_u16(id: u16) -> Option<MethodId> {
    match id {
        0 => Some(MethodId::ToString),
        1 => Some(MethodId::ValueOf),
        2 => Some(MethodId::HasOwnProperty),
        10 => Some(MethodId::ArrayPush),
        11 => Some(MethodId::ArrayPop),
        12 => Some(MethodId::ArrayJoin),
        13 => Some(MethodId::ArrayIndexOf),
        14 => Some(MethodId::ArrayIncludes),
        15 => Some(MethodId::ArrayMap),
        16 => Some(MethodId::ArrayFilter),
        17 => Some(MethodId::ArrayForEach),
        18 => Some(MethodId::ArraySlice),
        19 => Some(MethodId::ArrayShift),
        20 => Some(MethodId::ArrayUnshift),
        21 => Some(MethodId::ArraySplice),
        22 => Some(MethodId::ArraySort),
        23 => Some(MethodId::ArrayReverse),
        24 => Some(MethodId::ArrayConcat),
        25 => Some(MethodId::ArrayEvery),
        26 => Some(MethodId::ArraySome),
        27 => Some(MethodId::ArrayReduce),
        28 => Some(MethodId::ArrayReduceRight),
        29 => Some(MethodId::ArrayFill),
        500 => Some(MethodId::ArrayCopyWithin),
        501 => Some(MethodId::ArrayLastIndexOf),
        502 => Some(MethodId::ArrayFind),
        503 => Some(MethodId::ArrayFindIndex),
        504 => Some(MethodId::ArrayFindLast),
        505 => Some(MethodId::ArrayFindLastIndex),
        506 => Some(MethodId::ArrayToSorted),
        507 => Some(MethodId::ArrayToReversed),
        508 => Some(MethodId::ArrayToSpliced),
        509 => Some(MethodId::ArrayWith),
        510 => Some(MethodId::ArrayFlat),
        511 => Some(MethodId::ArrayFlatMap),
        512 => Some(MethodId::ArrayAt),
        513 => Some(MethodId::ArrayToString),
        514 => Some(MethodId::ArrayKeys),
        515 => Some(MethodId::ArrayValues),
        516 => Some(MethodId::ArrayEntries),
        30 => Some(MethodId::StringCharAt),
        31 => Some(MethodId::StringCharCodeAt),
        32 => Some(MethodId::StringIndexOf),
        33 => Some(MethodId::StringSlice),
        34 => Some(MethodId::StringToUpperCase),
        35 => Some(MethodId::StringToLowerCase),
        36 => Some(MethodId::StringTrim),
        37 => Some(MethodId::StringSplit),
        38 => Some(MethodId::StringReplace),
        39 => Some(MethodId::StringIncludes),
        40 => Some(MethodId::StringStartsWith),
        41 => Some(MethodId::StringEndsWith),
        42 => Some(MethodId::StringSubstring),
        43 => Some(MethodId::StringLastIndexOf),
        44 => Some(MethodId::StringRepeat),
        45 => Some(MethodId::StringPadStart),
        46 => Some(MethodId::StringPadEnd),
        47 => Some(MethodId::StringTrimStart),
        48 => Some(MethodId::StringTrimEnd),
        49 => Some(MethodId::StringAt),
        520 => Some(MethodId::StringConcat),
        521 => Some(MethodId::StringReplaceAll),
        522 => Some(MethodId::StringSearch),
        523 => Some(MethodId::StringMatch),
        524 => Some(MethodId::StringNormalize),
        525 => Some(MethodId::StringCodePointAt),
        526 => Some(MethodId::StringLocaleCompare),
        527 => Some(MethodId::StringMatchAll),
        528 => Some(MethodId::StringIsWellFormed),
        529 => Some(MethodId::StringToWellFormed),
        530 => Some(MethodId::ArrayToLocaleString),
        531 => Some(MethodId::ObjectToLocaleString),
        50 => Some(MethodId::ObjectKeys),
        51 => Some(MethodId::ObjectValues),
        52 => Some(MethodId::ObjectCreate),
        53 => Some(MethodId::ObjectDefineProperty),
        54 => Some(MethodId::ObjectGetPrototypeOf),
        55 => Some(MethodId::ObjectAssign),
        60 => Some(MethodId::ArrayIsArray),
        61 => Some(MethodId::ArrayFrom),
        62 => Some(MethodId::ArrayOf),
        63 => Some(MethodId::ArrayFromAsync),
        70 => Some(MethodId::MathAbs),
        71 => Some(MethodId::MathFloor),
        72 => Some(MethodId::MathCeil),
        73 => Some(MethodId::MathRound),
        74 => Some(MethodId::MathMax),
        75 => Some(MethodId::MathMin),
        76 => Some(MethodId::MathPow),
        77 => Some(MethodId::MathSqrt),
        78 => Some(MethodId::MathLog),
        79 => Some(MethodId::MathRandom),
        80 => Some(MethodId::MathTrunc),
        81 => Some(MethodId::MathSign),
        82 => Some(MethodId::MathCbrt),
        83 => Some(MethodId::MathLog2),
        84 => Some(MethodId::MathLog10),
        85 => Some(MethodId::MathLog1p),
        86 => Some(MethodId::MathExp),
        87 => Some(MethodId::MathExpm1),
        88 => Some(MethodId::MathSin),
        89 => Some(MethodId::MathCos),
        400 => Some(MethodId::MathTan),
        401 => Some(MethodId::MathAsin),
        402 => Some(MethodId::MathAcos),
        403 => Some(MethodId::MathAtan),
        404 => Some(MethodId::MathAtan2),
        405 => Some(MethodId::MathSinh),
        406 => Some(MethodId::MathCosh),
        407 => Some(MethodId::MathTanh),
        408 => Some(MethodId::MathAsinh),
        409 => Some(MethodId::MathAcosh),
        410 => Some(MethodId::MathAtanh),
        411 => Some(MethodId::MathHypot),
        412 => Some(MethodId::MathClz32),
        413 => Some(MethodId::MathImul),
        414 => Some(MethodId::MathFround),
        90 => Some(MethodId::NumberIsNaN),
        91 => Some(MethodId::NumberIsFinite),
        92 => Some(MethodId::NumberIsInteger),
        93 => Some(MethodId::NumberIsSafeInteger),
        94 => Some(MethodId::NumberParseInt),
        95 => Some(MethodId::NumberParseFloat),
        96 => Some(MethodId::NumberToFixed),
        97 => Some(MethodId::NumberToStringRadix),
        98 => Some(MethodId::NumberToPrecision),
        99 => Some(MethodId::NumberToExponential),
        100 => Some(MethodId::StringFromCharCode),
        101 => Some(MethodId::StringFromCodePoint),
        102 => Some(MethodId::StringRaw),
        110 => Some(MethodId::PromiseResolve),
        111 => Some(MethodId::PromiseReject),
        112 => Some(MethodId::PromiseAll),
        113 => Some(MethodId::PromiseRace),
        114 => Some(MethodId::PromiseAllSettled),
        115 => Some(MethodId::PromiseAny),
        116 => Some(MethodId::PromiseTry),
        117 => Some(MethodId::PromiseWithResolvers),
        120 => Some(MethodId::PromiseThen),
        121 => Some(MethodId::PromiseCatch),
        122 => Some(MethodId::PromiseFinally),
        130 => Some(MethodId::IteratorNext),
        131 => Some(MethodId::GeneratorNext),
        132 => Some(MethodId::GeneratorReturn),
        133 => Some(MethodId::GeneratorThrow),
        140 => Some(MethodId::MapGet),
        141 => Some(MethodId::MapSet),
        142 => Some(MethodId::MapHas),
        143 => Some(MethodId::MapDelete),
        144 => Some(MethodId::MapClear),
        145 => Some(MethodId::MapKeys),
        146 => Some(MethodId::MapValues),
        147 => Some(MethodId::MapEntries),
        148 => Some(MethodId::MapForEach),
        160 => Some(MethodId::SetAdd),
        161 => Some(MethodId::SetHas),
        162 => Some(MethodId::SetDelete),
        163 => Some(MethodId::SetClear),
        164 => Some(MethodId::SetValues),
        165 => Some(MethodId::SetEntries),
        166 => Some(MethodId::SetForEach),
        230 => Some(MethodId::WeakMapGet),
        231 => Some(MethodId::WeakMapSet),
        232 => Some(MethodId::WeakMapHas),
        233 => Some(MethodId::WeakMapDelete),
        234 => Some(MethodId::WeakSetAdd),
        235 => Some(MethodId::WeakSetHas),
        236 => Some(MethodId::WeakSetDelete),
        237 => Some(MethodId::WeakRefDeref),
        238 => Some(MethodId::FinRegRegister),
        239 => Some(MethodId::FinRegUnregister),
        180 => Some(MethodId::TypedArraySet),
        181 => Some(MethodId::TypedArraySubarray),
        182 => Some(MethodId::TypedArraySlice),
        183 => Some(MethodId::TypedArrayFill),
        184 => Some(MethodId::TypedArrayCopyWithin),
        185 => Some(MethodId::TypedArrayIndexOf),
        186 => Some(MethodId::TypedArrayLastIndexOf),
        187 => Some(MethodId::TypedArrayIncludes),
        188 => Some(MethodId::TypedArrayJoin),
        189 => Some(MethodId::TypedArrayReverse),
        190 => Some(MethodId::TypedArrayForEach),
        191 => Some(MethodId::TypedArrayKeys),
        192 => Some(MethodId::TypedArrayValues),
        193 => Some(MethodId::TypedArrayEntries),
        194 => Some(MethodId::TypedArrayMap),
        195 => Some(MethodId::TypedArrayFilter),
        196 => Some(MethodId::TypedArrayReduce),
        197 => Some(MethodId::TypedArrayReduceRight),
        198 => Some(MethodId::TypedArrayEvery),
        199 => Some(MethodId::TypedArraySome),
        200 => Some(MethodId::TypedArrayFind),
        201 => Some(MethodId::TypedArrayFindIndex),
        202 => Some(MethodId::TypedArrayFindLast),
        203 => Some(MethodId::TypedArrayFindLastIndex),
        204 => Some(MethodId::TypedArraySort),
        205 => Some(MethodId::TypedArrayToSorted),
        206 => Some(MethodId::TypedArrayToReversed),
        207 => Some(MethodId::TypedArrayWith),
        208 => Some(MethodId::TypedArrayAt),
        209 => Some(MethodId::TypedArrayToString),
        210 => Some(MethodId::TypedArrayToLocaleString),
        220 => Some(MethodId::TypedArrayFrom),
        221 => Some(MethodId::TypedArrayOf),
        300 => Some(MethodId::DateNow),
        301 => Some(MethodId::DateParse),
        302 => Some(MethodId::DateUTC),
        310 => Some(MethodId::DateGetFullYear),
        311 => Some(MethodId::DateGetMonth),
        312 => Some(MethodId::DateGetDate),
        313 => Some(MethodId::DateGetDay),
        314 => Some(MethodId::DateGetHours),
        315 => Some(MethodId::DateGetMinutes),
        316 => Some(MethodId::DateGetSeconds),
        317 => Some(MethodId::DateGetMilliseconds),
        320 => Some(MethodId::DateGetUTCFullYear),
        321 => Some(MethodId::DateGetUTCMonth),
        322 => Some(MethodId::DateGetUTCDate),
        323 => Some(MethodId::DateGetUTCDay),
        324 => Some(MethodId::DateGetUTCHours),
        325 => Some(MethodId::DateGetUTCMinutes),
        326 => Some(MethodId::DateGetUTCSeconds),
        327 => Some(MethodId::DateGetUTCMilliseconds),
        330 => Some(MethodId::DateSetFullYear),
        331 => Some(MethodId::DateSetMonth),
        332 => Some(MethodId::DateSetDate),
        333 => Some(MethodId::DateSetHours),
        334 => Some(MethodId::DateSetMinutes),
        335 => Some(MethodId::DateSetSeconds),
        336 => Some(MethodId::DateSetMilliseconds),
        340 => Some(MethodId::DateSetUTCFullYear),
        341 => Some(MethodId::DateSetUTCMonth),
        342 => Some(MethodId::DateSetUTCDate),
        343 => Some(MethodId::DateSetUTCHours),
        344 => Some(MethodId::DateSetUTCMinutes),
        345 => Some(MethodId::DateSetUTCSeconds),
        346 => Some(MethodId::DateSetUTCMilliseconds),
        350 => Some(MethodId::DateGetTime),
        351 => Some(MethodId::DateSetTime),
        352 => Some(MethodId::DateGetTimezoneOffset),
        353 => Some(MethodId::DateValueOf),
        360 => Some(MethodId::DateToString),
        361 => Some(MethodId::DateToDateString),
        362 => Some(MethodId::DateToTimeString),
        363 => Some(MethodId::DateToISOString),
        364 => Some(MethodId::DateToUTCString),
        365 => Some(MethodId::DateToJSON),
        366 => Some(MethodId::DateToLocaleDateString),
        367 => Some(MethodId::DateToLocaleString),
        368 => Some(MethodId::DateToLocaleTimeString),
        369 => Some(MethodId::DateToPrimitive),
        600 => Some(MethodId::FunctionCall),
        601 => Some(MethodId::FunctionApply),
        602 => Some(MethodId::FunctionBind),
        603 => Some(MethodId::FunctionToString),
        700 => Some(MethodId::ObjectEntries),
        701 => Some(MethodId::ObjectDefineProperties),
        702 => Some(MethodId::ObjectGetOwnPropertyDescriptor),
        703 => Some(MethodId::ObjectGetOwnPropertyDescriptors),
        704 => Some(MethodId::ObjectGetOwnPropertyNames),
        705 => Some(MethodId::ObjectSetPrototypeOf),
        706 => Some(MethodId::ObjectIs),
        707 => Some(MethodId::ObjectHasOwn),
        708 => Some(MethodId::ObjectFreeze),
        709 => Some(MethodId::ObjectSeal),
        710 => Some(MethodId::ObjectIsFrozen),
        711 => Some(MethodId::ObjectIsSealed),
        712 => Some(MethodId::ObjectPreventExtensions),
        713 => Some(MethodId::ObjectIsExtensible),
        714 => Some(MethodId::ObjectFromEntries),
        715 => Some(MethodId::PropertyIsEnumerable),
        716 => Some(MethodId::IsPrototypeOf),
        750 => Some(MethodId::JsonParse),
        751 => Some(MethodId::JsonStringify),
        760 => Some(MethodId::SymbolFor),
        761 => Some(MethodId::SymbolKeyFor),
        762 => Some(MethodId::StringSubstr),
        763 => Some(MethodId::ObjectGetOwnPropertySymbols),
        770 => Some(MethodId::EncodeURIComponent),
        771 => Some(MethodId::DecodeURIComponent),
        772 => Some(MethodId::EncodeURI),
        773 => Some(MethodId::DecodeURI),
        780 => Some(MethodId::BigIntAsUintN),
        781 => Some(MethodId::BigIntAsIntN),
        790 => Some(MethodId::ArrayBufferIsView),
        791 => Some(MethodId::ArrayBufferSlice),
        792 => Some(MethodId::ArrayBufferByteLength),
        793 => Some(MethodId::ArrayBufferResize),
        794 => Some(MethodId::ArrayBufferTransfer),
        795 => Some(MethodId::ArrayBufferTransferToFixedLength),
        796 => Some(MethodId::ArrayBufferResizable),
        797 => Some(MethodId::ArrayBufferMaxByteLength),
        798 => Some(MethodId::ArrayBufferDetached),
        800 => Some(MethodId::RegExpTest),
        801 => Some(MethodId::RegExpExec),
        802 => Some(MethodId::RegExpToString),
        803 => Some(MethodId::RegExpSymbolMatch),
        804 => Some(MethodId::RegExpSymbolReplace),
        805 => Some(MethodId::RegExpSymbolSearch),
        806 => Some(MethodId::RegExpSymbolSplit),
        807 => Some(MethodId::RegExpSymbolMatchAll),
        810 => Some(MethodId::ReflectApply),
        811 => Some(MethodId::ReflectConstruct),
        812 => Some(MethodId::ReflectDefineProperty),
        813 => Some(MethodId::ReflectDeleteProperty),
        814 => Some(MethodId::ReflectGet),
        815 => Some(MethodId::ReflectGetOwnPropertyDescriptor),
        816 => Some(MethodId::ReflectGetPrototypeOf),
        817 => Some(MethodId::ReflectHas),
        818 => Some(MethodId::ReflectIsExtensible),
        819 => Some(MethodId::ReflectOwnKeys),
        820 => Some(MethodId::ReflectPreventExtensions),
        821 => Some(MethodId::ReflectSet),
        822 => Some(MethodId::ReflectSetPrototypeOf),
        830 => Some(MethodId::BooleanToString),
        831 => Some(MethodId::StringWrapperToString),
        832 => Some(MethodId::ErrorToString),
        833 => Some(MethodId::SetUnion),
        834 => Some(MethodId::SetIntersection),
        835 => Some(MethodId::SetDifference),
        836 => Some(MethodId::SetSymmetricDifference),
        837 => Some(MethodId::SetIsSubsetOf),
        838 => Some(MethodId::SetIsSupersetOf),
        839 => Some(MethodId::SetIsDisjointFrom),
        860 => Some(MethodId::MapGetOrInsert),
        861 => Some(MethodId::MapGetOrInsertComputed),
        862 => Some(MethodId::WeakMapGetOrInsert),
        863 => Some(MethodId::WeakMapGetOrInsertComputed),
        840 => Some(MethodId::DataViewGetInt8),
        841 => Some(MethodId::DataViewGetUint8),
        842 => Some(MethodId::DataViewGetInt16),
        843 => Some(MethodId::DataViewGetUint16),
        844 => Some(MethodId::DataViewGetInt32),
        845 => Some(MethodId::DataViewGetUint32),
        846 => Some(MethodId::DataViewGetFloat32),
        847 => Some(MethodId::DataViewGetFloat64),
        848 => Some(MethodId::DataViewGetBigInt64),
        849 => Some(MethodId::DataViewGetBigUint64),
        850 => Some(MethodId::DataViewSetInt8),
        851 => Some(MethodId::DataViewSetUint8),
        852 => Some(MethodId::DataViewSetInt16),
        853 => Some(MethodId::DataViewSetUint16),
        854 => Some(MethodId::DataViewSetInt32),
        855 => Some(MethodId::DataViewSetUint32),
        856 => Some(MethodId::DataViewSetFloat32),
        857 => Some(MethodId::DataViewSetFloat64),
        858 => Some(MethodId::DataViewSetBigInt64),
        859 => Some(MethodId::DataViewSetBigUint64),
        // Iterator helpers (ES2025)
        870 => Some(MethodId::IteratorMap),
        871 => Some(MethodId::IteratorFilter),
        872 => Some(MethodId::IteratorTake),
        873 => Some(MethodId::IteratorDrop),
        874 => Some(MethodId::IteratorFlatMap),
        875 => Some(MethodId::IteratorReduce),
        876 => Some(MethodId::IteratorToArray),
        877 => Some(MethodId::IteratorForEach),
        878 => Some(MethodId::IteratorSome),
        879 => Some(MethodId::IteratorEvery),
        880 => Some(MethodId::IteratorFind),
        881 => Some(MethodId::IteratorFrom),
        882 => Some(MethodId::ObjectGroupBy),
        883 => Some(MethodId::MapGroupBy),
        884 => Some(MethodId::IteratorHelperReturn),
        // Newer (ES2025) static helpers
        900 => Some(MethodId::RegExpEscape),
        901 => Some(MethodId::JsonRawJSON),
        902 => Some(MethodId::JsonIsRawJSON),
        903 => Some(MethodId::IteratorIdentity),
        904 => Some(MethodId::ProxyRevocable),
        905 => Some(MethodId::SpeciesGetter),
        906 => Some(MethodId::FunctionHasInstance),
        907 => Some(MethodId::ObjectDefineGetter),
        908 => Some(MethodId::ObjectDefineSetter),
        909 => Some(MethodId::ObjectLookupGetter),
        910 => Some(MethodId::ObjectLookupSetter),
        911 => Some(MethodId::RegExpFlagsGetter),
        912 => Some(MethodId::RegExpSourceGetter),
        913 => Some(MethodId::RegExpGlobalGetter),
        914 => Some(MethodId::RegExpIgnoreCaseGetter),
        915 => Some(MethodId::RegExpMultilineGetter),
        916 => Some(MethodId::RegExpDotAllGetter),
        917 => Some(MethodId::RegExpStickyGetter),
        918 => Some(MethodId::RegExpUnicodeGetter),
        919 => Some(MethodId::RegExpHasIndicesGetter),
        920 => Some(MethodId::RegExpUnicodeSetsGetter),
        921 => Some(MethodId::MapSizeGetter),
        922 => Some(MethodId::SetSizeGetter),
        923 => Some(MethodId::SymbolToPrimitive),
        924 => Some(MethodId::ObjectProtoGet),
        925 => Some(MethodId::ObjectProtoSet),
        926 => Some(MethodId::NumberValueOf),
        927 => Some(MethodId::BooleanValueOf),
        928 => Some(MethodId::StringValueOf),
        929 => Some(MethodId::SymbolDescriptionGetter),
        930 => Some(MethodId::BigIntToString),
        931 => Some(MethodId::BigIntValueOf),
        932 => Some(MethodId::TypedArrayToStringTagGetter),
        933 => Some(MethodId::SymbolToString),
        934 => Some(MethodId::SymbolValueOf),
        _ => None,
    }
}

/// Try to resolve a property name on a string value to a built-in method.
///
/// Returns the method value if the name matches a known string method,
/// or the property value for `length`.
pub fn resolve_string_method(val: JsValue, name: &str) -> Option<JsValue> {
    match name {
        "length" => {
            if let Some(ptr) = val.as_ptr() {
                let js_str: &JsString = unsafe { &*ptr.cast::<JsString>() };
                #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
                return Some(JsValue::new_int(js_str.len() as i32));
            }
            Some(JsValue::new_int(0))
        }
        "charAt" => Some(make_method_value(MethodId::StringCharAt)),
        "charCodeAt" => Some(make_method_value(MethodId::StringCharCodeAt)),
        "indexOf" => Some(make_method_value(MethodId::StringIndexOf)),
        "slice" => Some(make_method_value(MethodId::StringSlice)),
        "substring" => Some(make_method_value(MethodId::StringSubstring)),
        "toUpperCase" | "toLocaleUpperCase" => Some(make_method_value(MethodId::StringToUpperCase)),
        "toLowerCase" | "toLocaleLowerCase" => Some(make_method_value(MethodId::StringToLowerCase)),
        "trim" => Some(make_method_value(MethodId::StringTrim)),
        "split" => Some(make_method_value(MethodId::StringSplit)),
        "replace" => Some(make_method_value(MethodId::StringReplace)),
        "includes" => Some(make_method_value(MethodId::StringIncludes)),
        "startsWith" => Some(make_method_value(MethodId::StringStartsWith)),
        "endsWith" => Some(make_method_value(MethodId::StringEndsWith)),
        "lastIndexOf" => Some(make_method_value(MethodId::StringLastIndexOf)),
        "repeat" => Some(make_method_value(MethodId::StringRepeat)),
        "padStart" => Some(make_method_value(MethodId::StringPadStart)),
        "padEnd" => Some(make_method_value(MethodId::StringPadEnd)),
        "trimStart" | "trimLeft" => Some(make_method_value(MethodId::StringTrimStart)),
        "trimEnd" | "trimRight" => Some(make_method_value(MethodId::StringTrimEnd)),
        "at" => Some(make_method_value(MethodId::StringAt)),
        "concat" => Some(make_method_value(MethodId::StringConcat)),
        "replaceAll" => Some(make_method_value(MethodId::StringReplaceAll)),
        "search" => Some(make_method_value(MethodId::StringSearch)),
        "match" => Some(make_method_value(MethodId::StringMatch)),
        "matchAll" => Some(make_method_value(MethodId::StringMatchAll)),
        "isWellFormed" => Some(make_method_value(MethodId::StringIsWellFormed)),
        "toWellFormed" => Some(make_method_value(MethodId::StringToWellFormed)),
        "normalize" => Some(make_method_value(MethodId::StringNormalize)),
        "codePointAt" => Some(make_method_value(MethodId::StringCodePointAt)),
        "localeCompare" => Some(make_method_value(MethodId::StringLocaleCompare)),
        "substr" => Some(make_method_value(MethodId::StringSubstr)),
        "toString" => Some(make_method_value(MethodId::StringWrapperToString)),
        "valueOf" => Some(make_method_value(MethodId::StringValueOf)),
        _ => None,
    }
}

/// Resolve a string method by name only (for String wrapper objects).
fn resolve_string_method_name(name: &str) -> Option<JsValue> {
    match name {
        "charAt" => Some(make_method_value(MethodId::StringCharAt)),
        "charCodeAt" => Some(make_method_value(MethodId::StringCharCodeAt)),
        "indexOf" => Some(make_method_value(MethodId::StringIndexOf)),
        "slice" => Some(make_method_value(MethodId::StringSlice)),
        "substring" => Some(make_method_value(MethodId::StringSubstring)),
        "toUpperCase" | "toLocaleUpperCase" => Some(make_method_value(MethodId::StringToUpperCase)),
        "toLowerCase" | "toLocaleLowerCase" => Some(make_method_value(MethodId::StringToLowerCase)),
        "trim" => Some(make_method_value(MethodId::StringTrim)),
        "split" => Some(make_method_value(MethodId::StringSplit)),
        "replace" => Some(make_method_value(MethodId::StringReplace)),
        "includes" => Some(make_method_value(MethodId::StringIncludes)),
        "startsWith" => Some(make_method_value(MethodId::StringStartsWith)),
        "endsWith" => Some(make_method_value(MethodId::StringEndsWith)),
        "lastIndexOf" => Some(make_method_value(MethodId::StringLastIndexOf)),
        "repeat" => Some(make_method_value(MethodId::StringRepeat)),
        "padStart" => Some(make_method_value(MethodId::StringPadStart)),
        "padEnd" => Some(make_method_value(MethodId::StringPadEnd)),
        "trimStart" | "trimLeft" => Some(make_method_value(MethodId::StringTrimStart)),
        "trimEnd" | "trimRight" => Some(make_method_value(MethodId::StringTrimEnd)),
        "at" => Some(make_method_value(MethodId::StringAt)),
        "concat" => Some(make_method_value(MethodId::StringConcat)),
        "replaceAll" => Some(make_method_value(MethodId::StringReplaceAll)),
        "search" => Some(make_method_value(MethodId::StringSearch)),
        "match" => Some(make_method_value(MethodId::StringMatch)),
        "matchAll" => Some(make_method_value(MethodId::StringMatchAll)),
        "isWellFormed" => Some(make_method_value(MethodId::StringIsWellFormed)),
        "toWellFormed" => Some(make_method_value(MethodId::StringToWellFormed)),
        "normalize" => Some(make_method_value(MethodId::StringNormalize)),
        "codePointAt" => Some(make_method_value(MethodId::StringCodePointAt)),
        "localeCompare" => Some(make_method_value(MethodId::StringLocaleCompare)),
        "substr" => Some(make_method_value(MethodId::StringSubstr)),
        "toString" => Some(make_method_value(MethodId::StringWrapperToString)),
        "valueOf" => Some(make_method_value(MethodId::StringValueOf)),
        _ => None,
    }
}

/// Resolve an Array.prototype method name (used both for direct instance
/// lookups and for the `Array.prototype` static proxy).
pub fn resolve_array_prototype_method(name: &str) -> Option<JsValue> {
    match name {
        "push" => Some(make_method_value(MethodId::ArrayPush)),
        "pop" => Some(make_method_value(MethodId::ArrayPop)),
        "join" => Some(make_method_value(MethodId::ArrayJoin)),
        "indexOf" => Some(make_method_value(MethodId::ArrayIndexOf)),
        "includes" => Some(make_method_value(MethodId::ArrayIncludes)),
        "map" => Some(make_method_value(MethodId::ArrayMap)),
        "filter" => Some(make_method_value(MethodId::ArrayFilter)),
        "forEach" => Some(make_method_value(MethodId::ArrayForEach)),
        "slice" => Some(make_method_value(MethodId::ArraySlice)),
        "shift" => Some(make_method_value(MethodId::ArrayShift)),
        "unshift" => Some(make_method_value(MethodId::ArrayUnshift)),
        "splice" => Some(make_method_value(MethodId::ArraySplice)),
        "sort" => Some(make_method_value(MethodId::ArraySort)),
        "reverse" => Some(make_method_value(MethodId::ArrayReverse)),
        "concat" => Some(make_method_value(MethodId::ArrayConcat)),
        "every" => Some(make_method_value(MethodId::ArrayEvery)),
        "some" => Some(make_method_value(MethodId::ArraySome)),
        "reduce" => Some(make_method_value(MethodId::ArrayReduce)),
        "reduceRight" => Some(make_method_value(MethodId::ArrayReduceRight)),
        "fill" => Some(make_method_value(MethodId::ArrayFill)),
        "copyWithin" => Some(make_method_value(MethodId::ArrayCopyWithin)),
        "lastIndexOf" => Some(make_method_value(MethodId::ArrayLastIndexOf)),
        "find" => Some(make_method_value(MethodId::ArrayFind)),
        "findIndex" => Some(make_method_value(MethodId::ArrayFindIndex)),
        "findLast" => Some(make_method_value(MethodId::ArrayFindLast)),
        "findLastIndex" => Some(make_method_value(MethodId::ArrayFindLastIndex)),
        "toSorted" => Some(make_method_value(MethodId::ArrayToSorted)),
        "toReversed" => Some(make_method_value(MethodId::ArrayToReversed)),
        "toSpliced" => Some(make_method_value(MethodId::ArrayToSpliced)),
        "with" => Some(make_method_value(MethodId::ArrayWith)),
        "flat" => Some(make_method_value(MethodId::ArrayFlat)),
        "flatMap" => Some(make_method_value(MethodId::ArrayFlatMap)),
        "at" => Some(make_method_value(MethodId::ArrayAt)),
        "toString" => Some(make_method_value(MethodId::ArrayToString)),
        "keys" => Some(make_method_value(MethodId::ArrayKeys)),
        "values" => Some(make_method_value(MethodId::ArrayValues)),
        "entries" => Some(make_method_value(MethodId::ArrayEntries)),
        // Symbol.iterator => Array.prototype.values
        "@@symbol_1" => Some(make_method_value(MethodId::ArrayValues)),
        _ => None,
    }
}

/// Try to resolve a property name on an object value to a built-in method.
///
/// Checks whether the object is an array or error and returns the appropriate
/// built-in method value.
pub fn resolve_object_method(obj: &JsObject, name: &str) -> Option<JsValue> {
    // Array methods
    if obj.class_id() == CLASS_ARRAY
        && let Some(v) = resolve_array_prototype_method(name)
    {
        return Some(v);
    }
    // Arguments objects are array-like: expose Symbol.iterator (@@symbol_1)
    // and other Array.prototype methods so that arguments[Symbol.iterator]
    // returns the same function as [][Symbol.iterator].
    if obj.has_own_property_by_name("$$is_arguments") && name == "@@symbol_1" {
        return Some(make_method_value(MethodId::ArrayValues));
    }
    // Array.prototype proxy (returned from `Array.prototype` static access)
    if obj.has_own_property_by_name("$$array_proto_proxy")
        && let Some(v) = resolve_array_prototype_method(name)
    {
        return Some(v);
    }

    // Function.prototype proxy (returned from `Function.prototype` access)
    if obj.has_own_property_by_name("$$function_proto_proxy") {
        match name {
            "call" => return Some(make_method_value(MethodId::FunctionCall)),
            "apply" => return Some(make_method_value(MethodId::FunctionApply)),
            "bind" => return Some(make_method_value(MethodId::FunctionBind)),
            "toString" => return Some(make_method_value(MethodId::FunctionToString)),
            _ => {}
        }
    }

    // String.prototype proxy
    if obj.has_own_property_by_name("$$string_proto_proxy")
        && let Some(v) = resolve_string_method_name(name)
    {
        return Some(v);
    }

    // Number.prototype proxy
    if obj.has_own_property_by_name("$$number_proto_proxy")
        && let Some(v) = resolve_number_method(name)
    {
        return Some(v);
    }

    // Boolean.prototype proxy: toString returns "true"/"false", not "[object Boolean]"
    if obj.has_own_property_by_name("$$boolean_proto_proxy") {
        match name {
            "toString" => return Some(make_method_value(MethodId::BooleanToString)),
            "valueOf" => return Some(make_method_value(MethodId::BooleanValueOf)),
            _ => {}
        }
    }

    // Date.prototype proxy (returned from `Date.prototype` access)
    if obj.has_own_property_by_name("$$date_proto_proxy")
        && let Some(v) = resolve_date_method(name)
    {
        return Some(v);
    }

    // Map.prototype proxy (returned from `Map.prototype` access)
    if obj.has_own_property_by_name("$$map_proto_proxy") {
        match name {
            "get" => return Some(make_method_value(MethodId::MapGet)),
            "set" => return Some(make_method_value(MethodId::MapSet)),
            "has" => return Some(make_method_value(MethodId::MapHas)),
            "delete" => return Some(make_method_value(MethodId::MapDelete)),
            "clear" => return Some(make_method_value(MethodId::MapClear)),
            "keys" => return Some(make_method_value(MethodId::MapKeys)),
            "values" => return Some(make_method_value(MethodId::MapValues)),
            "entries" => return Some(make_method_value(MethodId::MapEntries)),
            "forEach" => return Some(make_method_value(MethodId::MapForEach)),
            "getOrInsert" => return Some(make_method_value(MethodId::MapGetOrInsert)),
            "getOrInsertComputed" => {
                return Some(make_method_value(MethodId::MapGetOrInsertComputed));
            }
            _ => {}
        }
    }

    // Set.prototype proxy (returned from `Set.prototype` access)
    if obj.has_own_property_by_name("$$set_proto_proxy") {
        match name {
            "add" => return Some(make_method_value(MethodId::SetAdd)),
            "has" => return Some(make_method_value(MethodId::SetHas)),
            "delete" => return Some(make_method_value(MethodId::SetDelete)),
            "clear" => return Some(make_method_value(MethodId::SetClear)),
            "values" | "keys" => return Some(make_method_value(MethodId::SetValues)),
            "entries" => return Some(make_method_value(MethodId::SetEntries)),
            "forEach" => return Some(make_method_value(MethodId::SetForEach)),
            "union" => return Some(make_method_value(MethodId::SetUnion)),
            "intersection" => return Some(make_method_value(MethodId::SetIntersection)),
            "difference" => return Some(make_method_value(MethodId::SetDifference)),
            "symmetricDifference" => {
                return Some(make_method_value(MethodId::SetSymmetricDifference));
            }
            "isSubsetOf" => return Some(make_method_value(MethodId::SetIsSubsetOf)),
            "isSupersetOf" => return Some(make_method_value(MethodId::SetIsSupersetOf)),
            "isDisjointFrom" => return Some(make_method_value(MethodId::SetIsDisjointFrom)),
            _ => {}
        }
    }

    // RegExp.prototype proxy (returned from `RegExp.prototype` access)
    if obj.has_own_property_by_name("$$regexp_proto_proxy") {
        match name {
            "test" => return Some(make_method_value(MethodId::RegExpTest)),
            "exec" => return Some(make_method_value(MethodId::RegExpExec)),
            "toString" => return Some(make_method_value(MethodId::RegExpToString)),
            "@@symbol_8" => return Some(make_method_value(MethodId::RegExpSymbolMatch)),
            "@@symbol_9" => return Some(make_method_value(MethodId::RegExpSymbolReplace)),
            "@@symbol_10" => return Some(make_method_value(MethodId::RegExpSymbolSearch)),
            "@@symbol_11" => return Some(make_method_value(MethodId::RegExpSymbolSplit)),
            _ => {}
        }
    }

    // Promise.prototype proxy (returned from `Promise.prototype` access)
    if obj.has_own_property_by_name("$$promise_proto_proxy")
        && let Some(v) = resolve_promise_instance_method(name)
    {
        return Some(v);
    }

    // Iterator.prototype proxy
    if obj.has_own_property_by_name("$$iterator_proto_proxy") {
        match name {
            "map" => return Some(make_method_value(MethodId::IteratorMap)),
            "filter" => return Some(make_method_value(MethodId::IteratorFilter)),
            "take" => return Some(make_method_value(MethodId::IteratorTake)),
            "drop" => return Some(make_method_value(MethodId::IteratorDrop)),
            "flatMap" => return Some(make_method_value(MethodId::IteratorFlatMap)),
            "reduce" => return Some(make_method_value(MethodId::IteratorReduce)),
            "toArray" => return Some(make_method_value(MethodId::IteratorToArray)),
            "forEach" => return Some(make_method_value(MethodId::IteratorForEach)),
            "some" => return Some(make_method_value(MethodId::IteratorSome)),
            "every" => return Some(make_method_value(MethodId::IteratorEvery)),
            "find" => return Some(make_method_value(MethodId::IteratorFind)),
            _ => {}
        }
    }

    // WeakMap.prototype proxy (returned from `WeakMap.prototype` access)
    if obj.has_own_property_by_name("$$weakmap_proto_proxy") {
        match name {
            "get" => return Some(make_method_value(MethodId::WeakMapGet)),
            "set" => return Some(make_method_value(MethodId::WeakMapSet)),
            "has" => return Some(make_method_value(MethodId::WeakMapHas)),
            "delete" => return Some(make_method_value(MethodId::WeakMapDelete)),
            "getOrInsert" => return Some(make_method_value(MethodId::WeakMapGetOrInsert)),
            "getOrInsertComputed" => {
                return Some(make_method_value(MethodId::WeakMapGetOrInsertComputed));
            }
            _ => {}
        }
    }

    // WeakSet.prototype proxy (returned from `WeakSet.prototype` access)
    if obj.has_own_property_by_name("$$weakset_proto_proxy") {
        match name {
            "add" => return Some(make_method_value(MethodId::WeakSetAdd)),
            "has" => return Some(make_method_value(MethodId::WeakSetHas)),
            "delete" => return Some(make_method_value(MethodId::WeakSetDelete)),
            _ => {}
        }
    }

    // Promise instance methods (detected via the `$$promise_state` marker)
    if obj.has_own_property_by_name("$$promise_state")
        && let Some(v) = resolve_promise_instance_method(name)
    {
        return Some(v);
    }

    // Map instance methods
    if obj.has_own_property_by_name("$$map_data") {
        match name {
            "get" => return Some(make_method_value(MethodId::MapGet)),
            "set" => return Some(make_method_value(MethodId::MapSet)),
            "has" => return Some(make_method_value(MethodId::MapHas)),
            "delete" => return Some(make_method_value(MethodId::MapDelete)),
            "clear" => return Some(make_method_value(MethodId::MapClear)),
            "keys" => return Some(make_method_value(MethodId::MapKeys)),
            "values" => return Some(make_method_value(MethodId::MapValues)),
            "entries" => return Some(make_method_value(MethodId::MapEntries)),
            "forEach" => return Some(make_method_value(MethodId::MapForEach)),
            "getOrInsert" => return Some(make_method_value(MethodId::MapGetOrInsert)),
            "getOrInsertComputed" => {
                return Some(make_method_value(MethodId::MapGetOrInsertComputed));
            }
            _ => {}
        }
    }

    // Set instance methods
    if obj.has_own_property_by_name("$$set_data") {
        match name {
            "add" => return Some(make_method_value(MethodId::SetAdd)),
            "has" => return Some(make_method_value(MethodId::SetHas)),
            "delete" => return Some(make_method_value(MethodId::SetDelete)),
            "clear" => return Some(make_method_value(MethodId::SetClear)),
            "values" | "keys" => return Some(make_method_value(MethodId::SetValues)),
            "entries" => return Some(make_method_value(MethodId::SetEntries)),
            "forEach" => return Some(make_method_value(MethodId::SetForEach)),
            "union" => return Some(make_method_value(MethodId::SetUnion)),
            "intersection" => return Some(make_method_value(MethodId::SetIntersection)),
            "difference" => return Some(make_method_value(MethodId::SetDifference)),
            "symmetricDifference" => {
                return Some(make_method_value(MethodId::SetSymmetricDifference));
            }
            "isSubsetOf" => return Some(make_method_value(MethodId::SetIsSubsetOf)),
            "isSupersetOf" => return Some(make_method_value(MethodId::SetIsSupersetOf)),
            "isDisjointFrom" => return Some(make_method_value(MethodId::SetIsDisjointFrom)),
            _ => {}
        }
    }

    // WeakMap instance methods
    if obj.has_own_property_by_name("$$weakmap_data") {
        match name {
            "get" => return Some(make_method_value(MethodId::WeakMapGet)),
            "set" => return Some(make_method_value(MethodId::WeakMapSet)),
            "has" => return Some(make_method_value(MethodId::WeakMapHas)),
            "delete" => return Some(make_method_value(MethodId::WeakMapDelete)),
            "getOrInsert" => return Some(make_method_value(MethodId::WeakMapGetOrInsert)),
            "getOrInsertComputed" => {
                return Some(make_method_value(MethodId::WeakMapGetOrInsertComputed));
            }
            _ => {}
        }
    }

    // WeakSet instance methods
    if obj.has_own_property_by_name("$$weakset_data") {
        match name {
            "add" => return Some(make_method_value(MethodId::WeakSetAdd)),
            "has" => return Some(make_method_value(MethodId::WeakSetHas)),
            "delete" => return Some(make_method_value(MethodId::WeakSetDelete)),
            _ => {}
        }
    }

    // WeakRef instance method
    if obj.has_own_property_by_name("$$weakref_target") && name == "deref" {
        return Some(make_method_value(MethodId::WeakRefDeref));
    }

    // ArrayBuffer instance methods
    if obj.has_own_property_by_name("$$is_array_buffer")
        || obj.has_own_property_by_name("$$arraybuffer_proto_proxy")
    {
        match name {
            "slice" => return Some(make_method_value(MethodId::ArrayBufferSlice)),
            "resize" => return Some(make_method_value(MethodId::ArrayBufferResize)),
            "transfer" => return Some(make_method_value(MethodId::ArrayBufferTransfer)),
            "transferToFixedLength" => {
                return Some(make_method_value(
                    MethodId::ArrayBufferTransferToFixedLength,
                ));
            }
            _ => {}
        }
    }

    // DataView instance methods
    if obj.has_own_property_by_name("$$is_data_view")
        || obj.has_own_property_by_name("$$dataview_proto_proxy")
    {
        match name {
            "getInt8" => return Some(make_method_value(MethodId::DataViewGetInt8)),
            "getUint8" => return Some(make_method_value(MethodId::DataViewGetUint8)),
            "getInt16" => return Some(make_method_value(MethodId::DataViewGetInt16)),
            "getUint16" => return Some(make_method_value(MethodId::DataViewGetUint16)),
            "getInt32" => return Some(make_method_value(MethodId::DataViewGetInt32)),
            "getUint32" => return Some(make_method_value(MethodId::DataViewGetUint32)),
            "getFloat32" => return Some(make_method_value(MethodId::DataViewGetFloat32)),
            "getFloat64" => return Some(make_method_value(MethodId::DataViewGetFloat64)),
            "getBigInt64" => return Some(make_method_value(MethodId::DataViewGetBigInt64)),
            "getBigUint64" => return Some(make_method_value(MethodId::DataViewGetBigUint64)),
            "setInt8" => return Some(make_method_value(MethodId::DataViewSetInt8)),
            "setUint8" => return Some(make_method_value(MethodId::DataViewSetUint8)),
            "setInt16" => return Some(make_method_value(MethodId::DataViewSetInt16)),
            "setUint16" => return Some(make_method_value(MethodId::DataViewSetUint16)),
            "setInt32" => return Some(make_method_value(MethodId::DataViewSetInt32)),
            "setUint32" => return Some(make_method_value(MethodId::DataViewSetUint32)),
            "setFloat32" => return Some(make_method_value(MethodId::DataViewSetFloat32)),
            "setFloat64" => return Some(make_method_value(MethodId::DataViewSetFloat64)),
            "setBigInt64" => return Some(make_method_value(MethodId::DataViewSetBigInt64)),
            "setBigUint64" => return Some(make_method_value(MethodId::DataViewSetBigUint64)),
            _ => {}
        }
    }

    // FinalizationRegistry instance methods
    if obj.has_own_property_by_name("$$finreg_callback") {
        match name {
            "register" => return Some(make_method_value(MethodId::FinRegRegister)),
            "unregister" => return Some(make_method_value(MethodId::FinRegUnregister)),
            _ => {}
        }
    }

    // Error instance methods
    if obj.class_id() == CLASS_ERROR && name == "toString" {
        return Some(make_method_value(MethodId::ErrorToString));
    }

    // RegExp instance methods
    if obj.class_id() == rjs_core::CLASS_REGEXP {
        match name {
            "test" => return Some(make_method_value(MethodId::RegExpTest)),
            "exec" => return Some(make_method_value(MethodId::RegExpExec)),
            "toString" => return Some(make_method_value(MethodId::RegExpToString)),
            "@@symbol_8" => return Some(make_method_value(MethodId::RegExpSymbolMatch)),
            "@@symbol_9" => return Some(make_method_value(MethodId::RegExpSymbolReplace)),
            "@@symbol_10" => return Some(make_method_value(MethodId::RegExpSymbolSearch)),
            "@@symbol_11" => return Some(make_method_value(MethodId::RegExpSymbolSplit)),
            _ => {}
        }
    }

    // TypedArray instance methods
    if obj.has_own_property_by_name("$$is_typed_array")
        && let Some(v) = resolve_typed_array_method(name)
    {
        return Some(v);
    }

    // Iterator instance method (detected via `$$iter_kind` marker)
    if obj.has_own_property_by_name("$$iter_kind") {
        match name {
            "next" => return Some(make_method_value(MethodId::IteratorNext)),
            "map" => return Some(make_method_value(MethodId::IteratorMap)),
            "filter" => return Some(make_method_value(MethodId::IteratorFilter)),
            "take" => return Some(make_method_value(MethodId::IteratorTake)),
            "drop" => return Some(make_method_value(MethodId::IteratorDrop)),
            "flatMap" => return Some(make_method_value(MethodId::IteratorFlatMap)),
            "reduce" => return Some(make_method_value(MethodId::IteratorReduce)),
            "toArray" => return Some(make_method_value(MethodId::IteratorToArray)),
            "forEach" => return Some(make_method_value(MethodId::IteratorForEach)),
            "some" => return Some(make_method_value(MethodId::IteratorSome)),
            "every" => return Some(make_method_value(MethodId::IteratorEvery)),
            "find" => return Some(make_method_value(MethodId::IteratorFind)),
            _ => {}
        }
    }
    // Iterator helper instance methods (detected via `$$iter_helper_kind` marker)
    if obj.has_own_property_by_name("$$iter_helper_kind") {
        match name {
            "next" => return Some(make_method_value(MethodId::IteratorNext)),
            "return" => return Some(make_method_value(MethodId::IteratorHelperReturn)),
            "map" => return Some(make_method_value(MethodId::IteratorMap)),
            "filter" => return Some(make_method_value(MethodId::IteratorFilter)),
            "take" => return Some(make_method_value(MethodId::IteratorTake)),
            "drop" => return Some(make_method_value(MethodId::IteratorDrop)),
            "flatMap" => return Some(make_method_value(MethodId::IteratorFlatMap)),
            "reduce" => return Some(make_method_value(MethodId::IteratorReduce)),
            "toArray" => return Some(make_method_value(MethodId::IteratorToArray)),
            "forEach" => return Some(make_method_value(MethodId::IteratorForEach)),
            "some" => return Some(make_method_value(MethodId::IteratorSome)),
            "every" => return Some(make_method_value(MethodId::IteratorEvery)),
            "find" => return Some(make_method_value(MethodId::IteratorFind)),
            _ => {}
        }
    }

    // Generator instance methods (detected via `__is_generator__` marker
    // installed by `generator::make_generator_object`).
    if obj.has_own_property_by_name("__is_generator__") {
        match name {
            "next" => return Some(make_method_value(MethodId::GeneratorNext)),
            "return" => return Some(make_method_value(MethodId::GeneratorReturn)),
            "throw" => return Some(make_method_value(MethodId::GeneratorThrow)),
            "map" => return Some(make_method_value(MethodId::IteratorMap)),
            "filter" => return Some(make_method_value(MethodId::IteratorFilter)),
            "take" => return Some(make_method_value(MethodId::IteratorTake)),
            "drop" => return Some(make_method_value(MethodId::IteratorDrop)),
            "flatMap" => return Some(make_method_value(MethodId::IteratorFlatMap)),
            "reduce" => return Some(make_method_value(MethodId::IteratorReduce)),
            "toArray" => return Some(make_method_value(MethodId::IteratorToArray)),
            "forEach" => return Some(make_method_value(MethodId::IteratorForEach)),
            "some" => return Some(make_method_value(MethodId::IteratorSome)),
            "every" => return Some(make_method_value(MethodId::IteratorEvery)),
            "find" => return Some(make_method_value(MethodId::IteratorFind)),
            _ => {}
        }
    }

    // Number wrapper object methods (new Number(42))
    if obj.class_id() == CLASS_NUMBER
        && let Some(v) = resolve_number_method(name)
    {
        return Some(v);
    }

    // Boolean wrapper object methods (new Boolean(true))
    if obj.class_id() == CLASS_BOOLEAN {
        match name {
            "toString" => return Some(make_method_value(MethodId::BooleanToString)),
            "valueOf" => return Some(make_method_value(MethodId::BooleanValueOf)),
            _ => {}
        }
    }

    // String wrapper object methods (new String("hello"))
    if obj.class_id() == CLASS_STRING {
        // String wrapper objects should support string prototype methods.
        // The primitive value extraction happens in the dispatch.
        if let Some(v) = resolve_string_method_name(name) {
            return Some(v);
        }
    }

    // Date instance methods (detected via CLASS_DATE)
    if obj.class_id() == CLASS_DATE
        && let Some(v) = resolve_date_method(name)
    {
        return Some(v);
    }

    // Function.prototype methods on callable objects (bound functions, class constructors)
    if obj.has_own_property_by_name("$$bound_target")
        || obj.has_own_property_by_name("$$class_ctor")
    {
        match name {
            "call" => return Some(make_method_value(MethodId::FunctionCall)),
            "apply" => return Some(make_method_value(MethodId::FunctionApply)),
            "bind" => return Some(make_method_value(MethodId::FunctionBind)),
            _ => {}
        }
    }

    // Walk the prototype chain to resolve methods inherited from built-in
    // prototypes. For example, an object whose `__proto__` is an array should
    // inherit Array.prototype methods such as `reduce` and `map`.
    {
        let mut proto = obj.get_proto();
        while let Some(p) = proto {
            let ancestor: &JsObject = unsafe { &*p };
            if ancestor.class_id() == CLASS_ARRAY
                && let Some(v) = resolve_array_prototype_method(name)
            {
                return Some(v);
            }
            if ancestor.has_own_property_by_name("$$array_proto_proxy")
                && let Some(v) = resolve_array_prototype_method(name)
            {
                return Some(v);
            }
            if ancestor.class_id() == CLASS_REGEXP {
                match name {
                    "test" => return Some(make_method_value(MethodId::RegExpTest)),
                    "exec" => return Some(make_method_value(MethodId::RegExpExec)),
                    "toString" => return Some(make_method_value(MethodId::RegExpToString)),
                    _ => {}
                }
            }
            proto = ancestor.get_proto();
        }
    }

    // Common methods on all objects
    match name {
        "toString" => Some(make_method_value(MethodId::ToString)),
        "toLocaleString" => Some(make_method_value(MethodId::ObjectToLocaleString)),
        "valueOf" => Some(make_method_value(MethodId::ValueOf)),
        "hasOwnProperty" => Some(make_method_value(MethodId::HasOwnProperty)),
        "propertyIsEnumerable" => Some(make_method_value(MethodId::PropertyIsEnumerable)),
        "isPrototypeOf" => Some(make_method_value(MethodId::IsPrototypeOf)),
        _ => None,
    }
}

/// Resolve a property access on the `Promise` builtin namespace.
pub fn resolve_promise_static(name: &str) -> Option<JsValue> {
    match name {
        "resolve" => Some(make_method_value(MethodId::PromiseResolve)),
        "reject" => Some(make_method_value(MethodId::PromiseReject)),
        "all" => Some(make_method_value(MethodId::PromiseAll)),
        "race" => Some(make_method_value(MethodId::PromiseRace)),
        "allSettled" => Some(make_method_value(MethodId::PromiseAllSettled)),
        "any" => Some(make_method_value(MethodId::PromiseAny)),
        "try" => Some(make_method_value(MethodId::PromiseTry)),
        "withResolvers" => Some(make_method_value(MethodId::PromiseWithResolvers)),
        _ => None,
    }
}

/// Resolve a property name on a Promise object to a built-in instance method.
pub fn resolve_promise_instance_method(name: &str) -> Option<JsValue> {
    match name {
        "then" => Some(make_method_value(MethodId::PromiseThen)),
        "catch" => Some(make_method_value(MethodId::PromiseCatch)),
        "finally" => Some(make_method_value(MethodId::PromiseFinally)),
        _ => None,
    }
}

/// Resolve a property access on the `Object` builtin namespace.
pub fn resolve_object_static(name: &str) -> Option<JsValue> {
    match name {
        "keys" => Some(make_method_value(MethodId::ObjectKeys)),
        "values" => Some(make_method_value(MethodId::ObjectValues)),
        "entries" => Some(make_method_value(MethodId::ObjectEntries)),
        "create" => Some(make_method_value(MethodId::ObjectCreate)),
        "defineProperty" => Some(make_method_value(MethodId::ObjectDefineProperty)),
        "defineProperties" => Some(make_method_value(MethodId::ObjectDefineProperties)),
        "getOwnPropertyDescriptor" => {
            Some(make_method_value(MethodId::ObjectGetOwnPropertyDescriptor))
        }
        "getOwnPropertyDescriptors" => {
            Some(make_method_value(MethodId::ObjectGetOwnPropertyDescriptors))
        }
        "getOwnPropertyNames" => Some(make_method_value(MethodId::ObjectGetOwnPropertyNames)),
        "getOwnPropertySymbols" => Some(make_method_value(MethodId::ObjectGetOwnPropertySymbols)),
        "getPrototypeOf" => Some(make_method_value(MethodId::ObjectGetPrototypeOf)),
        "setPrototypeOf" => Some(make_method_value(MethodId::ObjectSetPrototypeOf)),
        "assign" => Some(make_method_value(MethodId::ObjectAssign)),
        "is" => Some(make_method_value(MethodId::ObjectIs)),
        "hasOwn" => Some(make_method_value(MethodId::ObjectHasOwn)),
        "freeze" => Some(make_method_value(MethodId::ObjectFreeze)),
        "seal" => Some(make_method_value(MethodId::ObjectSeal)),
        "isFrozen" => Some(make_method_value(MethodId::ObjectIsFrozen)),
        "isSealed" => Some(make_method_value(MethodId::ObjectIsSealed)),
        "preventExtensions" => Some(make_method_value(MethodId::ObjectPreventExtensions)),
        "isExtensible" => Some(make_method_value(MethodId::ObjectIsExtensible)),
        "fromEntries" => Some(make_method_value(MethodId::ObjectFromEntries)),
        "groupBy" => Some(make_method_value(MethodId::ObjectGroupBy)),
        _ => None,
    }
}

/// Resolve a property access on the `Array` builtin namespace.
pub fn resolve_array_static(name: &str) -> Option<JsValue> {
    match name {
        "isArray" => Some(make_method_value(MethodId::ArrayIsArray)),
        "from" => Some(make_method_value(MethodId::ArrayFrom)),
        "of" => Some(make_method_value(MethodId::ArrayOf)),
        "fromAsync" => Some(make_method_value(MethodId::ArrayFromAsync)),
        _ => None,
    }
}

/// Resolve a property access on the `Math` builtin namespace.
pub fn resolve_math_static(name: &str) -> Option<JsValue> {
    match name {
        "abs" => Some(make_method_value(MethodId::MathAbs)),
        "floor" => Some(make_method_value(MethodId::MathFloor)),
        "ceil" => Some(make_method_value(MethodId::MathCeil)),
        "round" => Some(make_method_value(MethodId::MathRound)),
        "max" => Some(make_method_value(MethodId::MathMax)),
        "min" => Some(make_method_value(MethodId::MathMin)),
        "pow" => Some(make_method_value(MethodId::MathPow)),
        "sqrt" => Some(make_method_value(MethodId::MathSqrt)),
        "log" => Some(make_method_value(MethodId::MathLog)),
        "random" => Some(make_method_value(MethodId::MathRandom)),
        "trunc" => Some(make_method_value(MethodId::MathTrunc)),
        "sign" => Some(make_method_value(MethodId::MathSign)),
        "cbrt" => Some(make_method_value(MethodId::MathCbrt)),
        "log2" => Some(make_method_value(MethodId::MathLog2)),
        "log10" => Some(make_method_value(MethodId::MathLog10)),
        "log1p" => Some(make_method_value(MethodId::MathLog1p)),
        "exp" => Some(make_method_value(MethodId::MathExp)),
        "expm1" => Some(make_method_value(MethodId::MathExpm1)),
        "sin" => Some(make_method_value(MethodId::MathSin)),
        "cos" => Some(make_method_value(MethodId::MathCos)),
        "tan" => Some(make_method_value(MethodId::MathTan)),
        "asin" => Some(make_method_value(MethodId::MathAsin)),
        "acos" => Some(make_method_value(MethodId::MathAcos)),
        "atan" => Some(make_method_value(MethodId::MathAtan)),
        "atan2" => Some(make_method_value(MethodId::MathAtan2)),
        "sinh" => Some(make_method_value(MethodId::MathSinh)),
        "cosh" => Some(make_method_value(MethodId::MathCosh)),
        "tanh" => Some(make_method_value(MethodId::MathTanh)),
        "asinh" => Some(make_method_value(MethodId::MathAsinh)),
        "acosh" => Some(make_method_value(MethodId::MathAcosh)),
        "atanh" => Some(make_method_value(MethodId::MathAtanh)),
        "hypot" => Some(make_method_value(MethodId::MathHypot)),
        "clz32" => Some(make_method_value(MethodId::MathClz32)),
        "imul" => Some(make_method_value(MethodId::MathImul)),
        "fround" => Some(make_method_value(MethodId::MathFround)),
        "PI" => Some(JsValue::new_float64(std::f64::consts::PI)),
        "E" => Some(JsValue::new_float64(std::f64::consts::E)),
        "LN2" => Some(JsValue::new_float64(std::f64::consts::LN_2)),
        "LN10" => Some(JsValue::new_float64(std::f64::consts::LN_10)),
        "LOG2E" => Some(JsValue::new_float64(std::f64::consts::LOG2_E)),
        "LOG10E" => Some(JsValue::new_float64(std::f64::consts::LOG10_E)),
        "SQRT2" => Some(JsValue::new_float64(std::f64::consts::SQRT_2)),
        "SQRT1_2" => Some(JsValue::new_float64(std::f64::consts::FRAC_1_SQRT_2)),
        _ => None,
    }
}

/// Resolve a property access on the `Number` builtin namespace.
pub fn resolve_number_static(name: &str) -> Option<JsValue> {
    match name {
        "isNaN" => Some(make_method_value(MethodId::NumberIsNaN)),
        "isFinite" => Some(make_method_value(MethodId::NumberIsFinite)),
        "isInteger" => Some(make_method_value(MethodId::NumberIsInteger)),
        "isSafeInteger" => Some(make_method_value(MethodId::NumberIsSafeInteger)),
        "parseInt" => Some(make_method_value(MethodId::NumberParseInt)),
        "parseFloat" => Some(make_method_value(MethodId::NumberParseFloat)),
        "prototype" => None, // resolved elsewhere
        "MAX_SAFE_INTEGER" => Some(JsValue::new_float64(9_007_199_254_740_991.0)),
        "MIN_SAFE_INTEGER" => Some(JsValue::new_float64(-9_007_199_254_740_991.0)),
        "MAX_VALUE" => Some(JsValue::new_float64(f64::MAX)),
        // JS Number.MIN_VALUE is the smallest positive subnormal (5e-324),
        // NOT Rust's f64::MIN_POSITIVE which is the smallest normal.
        "MIN_VALUE" => Some(JsValue::new_float64(5e-324)),
        "POSITIVE_INFINITY" => Some(JsValue::new_float64(f64::INFINITY)),
        "NEGATIVE_INFINITY" => Some(JsValue::new_float64(f64::NEG_INFINITY)),
        "NaN" => Some(JsValue::new_float64(f64::NAN)),
        "EPSILON" => Some(JsValue::new_float64(f64::EPSILON)),
        _ => None,
    }
}

/// Resolve a property access on a number value (Number.prototype methods).
pub fn resolve_number_method(name: &str) -> Option<JsValue> {
    match name {
        "toFixed" => Some(make_method_value(MethodId::NumberToFixed)),
        "toString" => Some(make_method_value(MethodId::NumberToStringRadix)),
        "valueOf" => Some(make_method_value(MethodId::NumberValueOf)),
        "toLocaleString" => Some(make_method_value(MethodId::ObjectToLocaleString)),
        "toPrecision" => Some(make_method_value(MethodId::NumberToPrecision)),
        "toExponential" => Some(make_method_value(MethodId::NumberToExponential)),
        "constructor" => None,
        _ => None,
    }
}

/// Resolve a property name on a typed array object to a built-in method.
fn resolve_typed_array_method(name: &str) -> Option<JsValue> {
    match name {
        "set" => Some(make_method_value(MethodId::TypedArraySet)),
        "subarray" => Some(make_method_value(MethodId::TypedArraySubarray)),
        "slice" => Some(make_method_value(MethodId::TypedArraySlice)),
        "fill" => Some(make_method_value(MethodId::TypedArrayFill)),
        "copyWithin" => Some(make_method_value(MethodId::TypedArrayCopyWithin)),
        "indexOf" => Some(make_method_value(MethodId::TypedArrayIndexOf)),
        "lastIndexOf" => Some(make_method_value(MethodId::TypedArrayLastIndexOf)),
        "includes" => Some(make_method_value(MethodId::TypedArrayIncludes)),
        "join" => Some(make_method_value(MethodId::TypedArrayJoin)),
        "reverse" => Some(make_method_value(MethodId::TypedArrayReverse)),
        "forEach" => Some(make_method_value(MethodId::TypedArrayForEach)),
        "keys" => Some(make_method_value(MethodId::TypedArrayKeys)),
        "values" => Some(make_method_value(MethodId::TypedArrayValues)),
        "entries" => Some(make_method_value(MethodId::TypedArrayEntries)),
        "map" => Some(make_method_value(MethodId::TypedArrayMap)),
        "filter" => Some(make_method_value(MethodId::TypedArrayFilter)),
        "reduce" => Some(make_method_value(MethodId::TypedArrayReduce)),
        "reduceRight" => Some(make_method_value(MethodId::TypedArrayReduceRight)),
        "every" => Some(make_method_value(MethodId::TypedArrayEvery)),
        "some" => Some(make_method_value(MethodId::TypedArraySome)),
        "find" => Some(make_method_value(MethodId::TypedArrayFind)),
        "findIndex" => Some(make_method_value(MethodId::TypedArrayFindIndex)),
        "findLast" => Some(make_method_value(MethodId::TypedArrayFindLast)),
        "findLastIndex" => Some(make_method_value(MethodId::TypedArrayFindLastIndex)),
        "sort" => Some(make_method_value(MethodId::TypedArraySort)),
        "toSorted" => Some(make_method_value(MethodId::TypedArrayToSorted)),
        "toReversed" => Some(make_method_value(MethodId::TypedArrayToReversed)),
        "with" => Some(make_method_value(MethodId::TypedArrayWith)),
        "at" => Some(make_method_value(MethodId::TypedArrayAt)),
        "toString" => Some(make_method_value(MethodId::TypedArrayToString)),
        "toLocaleString" => Some(make_method_value(MethodId::TypedArrayToLocaleString)),
        _ => None,
    }
}

/// Resolve a property access on a TypedArray constructor (e.g., `Uint8Array.from`).
pub fn resolve_typed_array_static(name: &str) -> Option<JsValue> {
    match name {
        "from" => Some(make_method_value(MethodId::TypedArrayFrom)),
        "of" => Some(make_method_value(MethodId::TypedArrayOf)),
        _ => None,
    }
}

/// Resolve a property access on the `JSON` builtin namespace (e.g., `JSON.parse`).
pub fn resolve_json_static(name: &str) -> Option<JsValue> {
    match name {
        "parse" => Some(make_method_value(MethodId::JsonParse)),
        "stringify" => Some(make_method_value(MethodId::JsonStringify)),
        "rawJSON" => Some(make_method_value(MethodId::JsonRawJSON)),
        "isRawJSON" => Some(make_method_value(MethodId::JsonIsRawJSON)),
        _ => None,
    }
}

/// Resolve a property access on the `RegExp` builtin namespace.
pub fn resolve_regexp_static(name: &str) -> Option<JsValue> {
    match name {
        "escape" => Some(make_method_value(MethodId::RegExpEscape)),
        _ => None,
    }
}

/// Resolve a property access on the `Proxy` builtin constructor.
pub fn resolve_proxy_static(name: &str) -> Option<JsValue> {
    match name {
        "revocable" => Some(make_method_value(MethodId::ProxyRevocable)),
        _ => None,
    }
}

/// Resolve a property access on the `Reflect` builtin namespace.
pub fn resolve_reflect_static(name: &str) -> Option<JsValue> {
    match name {
        "apply" => Some(make_method_value(MethodId::ReflectApply)),
        "construct" => Some(make_method_value(MethodId::ReflectConstruct)),
        "defineProperty" => Some(make_method_value(MethodId::ReflectDefineProperty)),
        "deleteProperty" => Some(make_method_value(MethodId::ReflectDeleteProperty)),
        "get" => Some(make_method_value(MethodId::ReflectGet)),
        "getOwnPropertyDescriptor" => {
            Some(make_method_value(MethodId::ReflectGetOwnPropertyDescriptor))
        }
        "getPrototypeOf" => Some(make_method_value(MethodId::ReflectGetPrototypeOf)),
        "has" => Some(make_method_value(MethodId::ReflectHas)),
        "isExtensible" => Some(make_method_value(MethodId::ReflectIsExtensible)),
        "ownKeys" => Some(make_method_value(MethodId::ReflectOwnKeys)),
        "preventExtensions" => Some(make_method_value(MethodId::ReflectPreventExtensions)),
        "set" => Some(make_method_value(MethodId::ReflectSet)),
        "setPrototypeOf" => Some(make_method_value(MethodId::ReflectSetPrototypeOf)),
        _ => None,
    }
}

/// Resolve a property access on the `Date` builtin namespace (e.g., `Date.now`).
pub fn resolve_date_static(name: &str) -> Option<JsValue> {
    match name {
        "now" => Some(make_method_value(MethodId::DateNow)),
        "parse" => Some(make_method_value(MethodId::DateParse)),
        "UTC" => Some(make_method_value(MethodId::DateUTC)),
        "prototype" => None,
        _ => None,
    }
}

/// Resolve a property name on a Date instance to a built-in method.
pub fn resolve_date_method(name: &str) -> Option<JsValue> {
    match name {
        // Getters (local)
        "getFullYear" => Some(make_method_value(MethodId::DateGetFullYear)),
        "getMonth" => Some(make_method_value(MethodId::DateGetMonth)),
        "getDate" => Some(make_method_value(MethodId::DateGetDate)),
        "getDay" => Some(make_method_value(MethodId::DateGetDay)),
        "getHours" => Some(make_method_value(MethodId::DateGetHours)),
        "getMinutes" => Some(make_method_value(MethodId::DateGetMinutes)),
        "getSeconds" => Some(make_method_value(MethodId::DateGetSeconds)),
        "getMilliseconds" => Some(make_method_value(MethodId::DateGetMilliseconds)),
        // Getters (UTC)
        "getUTCFullYear" => Some(make_method_value(MethodId::DateGetUTCFullYear)),
        "getUTCMonth" => Some(make_method_value(MethodId::DateGetUTCMonth)),
        "getUTCDate" => Some(make_method_value(MethodId::DateGetUTCDate)),
        "getUTCDay" => Some(make_method_value(MethodId::DateGetUTCDay)),
        "getUTCHours" => Some(make_method_value(MethodId::DateGetUTCHours)),
        "getUTCMinutes" => Some(make_method_value(MethodId::DateGetUTCMinutes)),
        "getUTCSeconds" => Some(make_method_value(MethodId::DateGetUTCSeconds)),
        "getUTCMilliseconds" => Some(make_method_value(MethodId::DateGetUTCMilliseconds)),
        // Setters (local)
        "setFullYear" => Some(make_method_value(MethodId::DateSetFullYear)),
        "setMonth" => Some(make_method_value(MethodId::DateSetMonth)),
        "setDate" => Some(make_method_value(MethodId::DateSetDate)),
        "setHours" => Some(make_method_value(MethodId::DateSetHours)),
        "setMinutes" => Some(make_method_value(MethodId::DateSetMinutes)),
        "setSeconds" => Some(make_method_value(MethodId::DateSetSeconds)),
        "setMilliseconds" => Some(make_method_value(MethodId::DateSetMilliseconds)),
        // Setters (UTC)
        "setUTCFullYear" => Some(make_method_value(MethodId::DateSetUTCFullYear)),
        "setUTCMonth" => Some(make_method_value(MethodId::DateSetUTCMonth)),
        "setUTCDate" => Some(make_method_value(MethodId::DateSetUTCDate)),
        "setUTCHours" => Some(make_method_value(MethodId::DateSetUTCHours)),
        "setUTCMinutes" => Some(make_method_value(MethodId::DateSetUTCMinutes)),
        "setUTCSeconds" => Some(make_method_value(MethodId::DateSetUTCSeconds)),
        "setUTCMilliseconds" => Some(make_method_value(MethodId::DateSetUTCMilliseconds)),
        // Other
        "getTime" => Some(make_method_value(MethodId::DateGetTime)),
        "setTime" => Some(make_method_value(MethodId::DateSetTime)),
        "getTimezoneOffset" => Some(make_method_value(MethodId::DateGetTimezoneOffset)),
        "valueOf" => Some(make_method_value(MethodId::DateValueOf)),
        // String conversion
        "toString" => Some(make_method_value(MethodId::DateToString)),
        "toDateString" => Some(make_method_value(MethodId::DateToDateString)),
        "toTimeString" => Some(make_method_value(MethodId::DateToTimeString)),
        "toISOString" => Some(make_method_value(MethodId::DateToISOString)),
        "toUTCString" | "toGMTString" => Some(make_method_value(MethodId::DateToUTCString)),
        "toJSON" => Some(make_method_value(MethodId::DateToJSON)),
        "toLocaleDateString" => Some(make_method_value(MethodId::DateToLocaleDateString)),
        "toLocaleString" => Some(make_method_value(MethodId::DateToLocaleString)),
        "toLocaleTimeString" => Some(make_method_value(MethodId::DateToLocaleTimeString)),
        // Symbol.toPrimitive would need special handling
        _ => None,
    }
}

/// Resolve a property access on the `String` builtin namespace.
pub fn resolve_string_static(name: &str) -> Option<JsValue> {
    match name {
        "fromCharCode" => Some(make_method_value(MethodId::StringFromCharCode)),
        "fromCodePoint" => Some(make_method_value(MethodId::StringFromCodePoint)),
        "raw" => Some(make_method_value(MethodId::StringRaw)),
        _ => None,
    }
}

/// Extract a Rust string from a `JsValue` that has the String tag.
pub fn js_value_to_rust_string(val: JsValue) -> String {
    if let Some(ptr) = val.as_ptr()
        && val.is_string()
    {
        let js_str: &JsString = unsafe { &*ptr.cast::<JsString>() };
        return js_str.to_rust_string();
    }
    String::new()
}

/// Maximum "safe" length for array materialization. Any call that would
/// require collecting more elements than this is clamped to avoid huge
/// allocations in adversarial tests that set `length` to absurd values
/// (e.g. `2**53 - 1`). Tests that genuinely need larger sparse lengths must
/// not go through `collect_array_elements`.
const MAX_COLLECT_LEN: i32 = 1 << 24;

/// Get the array length from an object, implementing a clamped ECMAScript
/// `ToLength` semantics that fits in `i32`. Negative values and NaN become
/// 0; values exceeding `i32::MAX` are saturated. This guarantees callers can
/// always safely cast to `usize` without overflow.
pub fn get_array_length(obj: &JsObject) -> i32 {
    // Walk prototype chain so inherited `length` (e.g. from
    // Boolean.prototype.length) is visible, matching ECMAScript
    // `LengthOfArrayLike` which uses `Get(O, "length")`.
    let Some(v) = obj.get_property_by_name("length") else {
        return 0;
    };
    if let Some(i) = v.as_int() {
        if i <= 0 { 0 } else { i }
    } else if let Some(f) = v.as_float64() {
        to_length_i32(f)
    } else if let Some(b) = v.as_bool() {
        // ToLength(true) = 1, ToLength(false) = 0
        i32::from(b)
    } else if v.is_string() {
        // ToLength coerces string to number first (including hex literals)
        let s = js_value_to_rust_string(v);
        let trimmed = s.trim();
        if trimmed.is_empty() {
            0
        } else if let Some(rest) = trimmed
            .strip_prefix("0x")
            .or_else(|| trimmed.strip_prefix("0X"))
        {
            i64::from_str_radix(rest, 16).map_or(0, |n| to_length_i32(n as f64))
        } else {
            trimmed.parse::<f64>().map_or(0, to_length_i32)
        }
    } else if v.is_object() {
        // Object with $$primitive_value (Number/Boolean wrappers)
        if let Some(ptr) = v.as_ptr() {
            let len_obj: &JsObject = unsafe { &*ptr.cast::<JsObject>() };
            if let Some(prim) = len_obj.get_property_by_name("$$primitive_value") {
                if let Some(i) = prim.as_int() {
                    return if i <= 0 { 0 } else { i };
                }
                if let Some(f) = prim.as_float64() {
                    return to_length_i32(f);
                }
                if let Some(b) = prim.as_bool() {
                    return i32::from(b);
                }
            }
        }
        0
    } else {
        // null, undefined, and other types all coerce to 0
        0
    }
}

/// ECMAScript `ToLength` clamped into an `i32`. NaN and negatives become 0;
/// values above `i32::MAX` saturate to `i32::MAX`.
#[inline]
pub fn to_length_i32(f: f64) -> i32 {
    if f.is_nan() || f <= 0.0 {
        return 0;
    }
    if f >= f64::from(i32::MAX) {
        return i32::MAX;
    }
    f.trunc() as i32
}

/// Collect array elements from an object into a Vec.
///
/// Safety: clamps allocation to `MAX_COLLECT_LEN` to avoid OOM / capacity
/// overflow panics when `length` is set to adversarial values. Callers that
/// need to handle huge sparse lengths must iterate lazily instead.
pub fn collect_array_elements(obj: &JsObject) -> Vec<JsValue> {
    let raw_len = get_array_length(obj);
    let len = raw_len.clamp(0, MAX_COLLECT_LEN) as usize;
    let mut elements = Vec::with_capacity(len);
    for i in 0..len {
        // Walk prototype chain so inherited indexed properties (e.g.
        // Boolean.prototype[0]) are visible, matching ECMAScript Get(O, P).
        let val = obj
            .get_property_by_name(&i.to_string())
            .unwrap_or(JsValue::UNDEFINED);
        elements.push(val);
    }
    elements
}

/// Convert a `JsValue` to string for method dispatch (simplified `ToString`).
pub fn value_to_string(val: JsValue) -> String {
    match val.tag() {
        t if t == JsTag::String as i32 => js_value_to_rust_string(val),
        t if t == JsTag::Int as i32 => val
            .as_int()
            .map_or_else(|| "0".to_owned(), |i| i.to_string()),
        t if t == JsTag::Float64 as i32 => {
            let f = val.as_float64().unwrap_or(0.0);
            js_format_float64(f)
        }
        t if t == JsTag::Bool as i32 => {
            if val.as_bool().unwrap_or(false) {
                "true".to_owned()
            } else {
                "false".to_owned()
            }
        }
        t if t == JsTag::Null as i32 => "null".to_owned(),
        t if t == JsTag::Undefined as i32 => "undefined".to_owned(),
        t if t == JsTag::Object as i32 => object_to_string(val),
        t if t == JsTag::ShortBigInt as i32 => val
            .as_short_big_int()
            .map_or_else(String::new, |i| i.to_string()),
        t if t == JsTag::BigInt as i32 => val.as_ptr().map_or_else(String::new, |p| {
            let bi: &rjs_core::JsBigInt = unsafe { &*p.cast::<rjs_core::JsBigInt>() };
            bi.value.to_string()
        }),
        _ => String::new(),
    }
}

/// Convert an object value to string using toString() semantics.
/// Format a float64 as a JS string (ECMAScript `Number::toString()`).
pub fn js_format_float64(f: f64) -> String {
    if f.is_nan() {
        return "NaN".to_owned();
    }
    if f.is_infinite() {
        return if f > 0.0 {
            "Infinity".to_owned()
        } else {
            "-Infinity".to_owned()
        };
    }
    if f == 0.0 {
        return "0".to_owned();
    }
    // Integer-valued floats in safe integer range: no decimal
    if f.fract() == 0.0 && f.abs() < 1e20 && f.abs() < (1_u64 << 53) as f64 {
        #[allow(clippy::cast_possible_truncation)]
        let i = f as i64;
        return i.to_string();
    }
    let mut buf = ryu_js::Buffer::new();
    buf.format(f).to_owned()
}

fn object_to_string(val: JsValue) -> String {
    if let Some(ptr) = val.as_ptr() {
        let obj: &JsObject = unsafe { &*ptr.cast::<JsObject>() };
        // Check for wrapper primitive value
        if let Some(prim) = obj.get_own_property_by_name("$$primitive_value") {
            return value_to_string(prim);
        }
        // Array: join with commas
        if obj.class_id() == CLASS_ARRAY {
            return array_join_impl(obj, ",");
        }
        // Error: "ErrorType: message"
        if obj.class_id() == CLASS_ERROR {
            return error_to_string(obj);
        }
        // Date: toString()
        if obj.class_id() == CLASS_DATE
            && let rjs_core::ObjectData::Date(tv) = obj.data()
        {
            return crate::date::format_date(
                *tv,
                crate::date::DateFmt::Local,
                crate::date::DatePart::Both,
            )
            .unwrap_or_else(|| "Invalid Date".to_owned());
        }
        // Honor Symbol.toStringTag (well-known symbol id 5) so that
        // String(new Map()) returns "[object Map]" etc.
        if let Some(tag_val) = obj.get_property_by_name("@@symbol_5")
            && tag_val.is_string()
        {
            let tag = value_to_string(tag_val);
            return format!("[object {tag}]");
        }
    }
    "[object Object]".to_owned()
}

/// Join array elements with a separator.
pub fn array_join_impl(obj: &JsObject, sep: &str) -> String {
    let elements = collect_array_elements(obj);
    elements
        .iter()
        .map(|v| {
            if v.is_null_or_undefined() {
                String::new()
            } else {
                value_to_string(*v)
            }
        })
        .collect::<Vec<_>>()
        .join(sep)
}

/// Format an error object as "ErrorType: message".
fn error_to_string(obj: &JsObject) -> String {
    let name = obj
        .get_own_property_by_name("name")
        .map_or_else(|| "Error".to_owned(), value_to_string);
    let msg = obj.get_own_property_by_name("message");
    match msg {
        Some(m) if !m.is_undefined() => {
            let m_str = value_to_string(m);
            if m_str.is_empty() {
                name
            } else {
                format!("{name}: {m_str}")
            }
        }
        _ => name,
    }
}

/// Allocate a heap `JsString` and wrap it as a `JsValue` with the `String` tag.
pub fn make_string_value(s: &str) -> JsValue {
    let js_str = Box::new(JsString::from(s));
    let ptr = Box::into_raw(js_str).cast::<u8>();
    JsValue::new_ptr(JsTag::String, ptr)
}

/// Allocate a heap `JsString` from a sequence of UTF-16 code units (lone
/// surrogates allowed).
pub fn make_string_value_from_code_units(units: &[u16]) -> JsValue {
    let js_str = Box::new(JsString::from_code_units(units));
    let ptr = Box::into_raw(js_str).cast::<u8>();
    JsValue::new_ptr(JsTag::String, ptr)
}

/// Convert a JsValue to f64 for method argument coercion.
pub fn value_to_number(val: JsValue) -> f64 {
    match val.tag() {
        t if t == JsTag::Int as i32 => val.as_int().map_or(f64::NAN, f64::from),
        t if t == JsTag::Float64 as i32 => val.as_float64().unwrap_or(f64::NAN),
        t if t == JsTag::Bool as i32 => {
            if val.as_bool().unwrap_or(false) {
                1.0
            } else {
                0.0
            }
        }
        t if t == JsTag::Null as i32 => 0.0,
        t if t == JsTag::Undefined as i32 => f64::NAN,
        t if t == JsTag::String as i32 || t == JsTag::StringRope as i32 => {
            let s = val
                .as_ptr()
                .map(|p| unsafe { &*p.cast::<JsString>() }.to_rust_string())
                .unwrap_or_default();
            let trimmed = s.trim();
            if trimmed.is_empty() {
                0.0
            } else if trimmed == "Infinity" || trimmed == "+Infinity" {
                f64::INFINITY
            } else if trimmed == "-Infinity" {
                f64::NEG_INFINITY
            } else if let Some(rest) = trimmed
                .strip_prefix("0x")
                .or_else(|| trimmed.strip_prefix("0X"))
            {
                u64::from_str_radix(rest, 16).map_or(f64::NAN, |n| n as f64)
            } else if let Some(rest) = trimmed
                .strip_prefix("0o")
                .or_else(|| trimmed.strip_prefix("0O"))
            {
                u64::from_str_radix(rest, 8).map_or(f64::NAN, |n| n as f64)
            } else if let Some(rest) = trimmed
                .strip_prefix("0b")
                .or_else(|| trimmed.strip_prefix("0B"))
            {
                u64::from_str_radix(rest, 2).map_or(f64::NAN, |n| n as f64)
            } else {
                // Rust's f64::parse accepts "inf"/"infinity"/"nan" case-
                // insensitively, but ECMAScript only accepts exactly
                // "Infinity" / "+Infinity" / "-Infinity" (already handled
                // above).  Reject any other casing or "inf"/"nan" strings.
                let lower = trimmed.to_ascii_lowercase();
                if lower == "infinity"
                    || lower == "+infinity"
                    || lower == "-infinity"
                    || lower == "inf"
                    || lower == "+inf"
                    || lower == "-inf"
                    || lower == "nan"
                {
                    f64::NAN
                } else {
                    trimmed.parse::<f64>().unwrap_or(f64::NAN)
                }
            }
        }
        _ => f64::NAN,
    }
}

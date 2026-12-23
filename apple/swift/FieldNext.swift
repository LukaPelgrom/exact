import Foundation

let nextFieldTitle: String? = {
  // UIKit has a system Done item but no Next item. The keyboard can use a
  // language for which the app has no string catalog.
  let titles = [
    "ar": "التالي", "bg": "Напред", "ca": "Següent", "cs": "Další", "da": "Næste",
    "de": "Weiter", "el": "Επόμενο", "es": "Siguiente", "fi": "Seuraava", "fr": "Suivant",
    "he": "הבא", "hi": "अगला", "hr": "Dalje", "hu": "Következő", "id": "Berikutnya",
    "it": "Avanti", "ja": "次へ", "ko": "다음", "ms": "Seterusnya", "nb": "Neste",
    "nl": "Volgende", "pl": "Dalej", "pt": "Seguinte", "pt-BR": "Próximo", "ro": "Înainte",
    "ru": "Далее", "sk": "Ďalej", "sl": "Naprej", "sv": "Nästa", "th": "ถัดไป",
    "tr": "İleri", "uk": "Далі", "vi": "Tiếp", "zh-Hans": "下一步", "zh-Hant": "下一步",
  ]
  let language = Bundle.preferredLocalizations(
    from: ["en"] + titles.keys, forPreferences: Locale.preferredLanguages
  ).first
  return NSLocalizedString(
    "Next", value: language.flatMap { titles[$0] } ?? "Next", comment: "Move to the next field")
}()

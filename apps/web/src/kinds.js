export const KINDS = {
  book: { one: 'Libro', many: 'Libros', every: 'Todos', timed: false },
  article: { one: 'Artículo', many: 'Artículos', every: 'Todos', timed: false },
  podcast: { one: 'Podcast', many: 'Podcasts', every: 'Todos', timed: true },
  video: { one: 'Vídeo', many: 'Vídeos', every: 'Todos', timed: true },
  document: { one: 'Documento', many: 'Documentos', every: 'Todos', timed: false },
};
export const KIND_LIST = Object.keys(KINDS); // el orden es el código numérico de ZGR1
export const NO_KIND = 255;

export const fold = s => s.toLowerCase().replace(/[áàäâã]/g, 'a').replace(/[éèëê]/g, 'e').replace(/[íìïî]/g, 'i')
  .replace(/[óòöôõ]/g, 'o').replace(/[úùüû]/g, 'u').replace(/ç/g, 'c').trim().replace(/\s+/g, ' ');
